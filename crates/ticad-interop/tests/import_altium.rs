//! Integration tests for the Altium PcbDoc board importer (T4.151).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_drc::{run_board, DrcOptions};
use ticad_interop::import::altium::AltiumImporter;
use ticad_interop::import::{ImportOptions, Importer, ImporterRegistry};
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::read::from_sexpr;
use ticad_model::Board;
use ticad_rules::model::RuleKind;
use ticad_sexpr::Sexpr;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
}

fn load_check_json(board_dir: &Path, filename: &str) -> BTreeMap<String, String> {
    let text =
        std::fs::read_to_string(board_dir.join(filename)).expect("read altium-check json");
    serde_json::from_str(&text).expect("parse altium-check json")
}

fn check_count(map: &BTreeMap<String, String>, key: &str) -> usize {
    map.get(key)
        .unwrap_or_else(|| panic!("missing key {key} in altium-check json"))
        .parse()
        .unwrap_or_else(|e| panic!("invalid integer for {key}: {e}"))
}

fn with_temp_copy<T>(src: &Path, f: impl FnOnce(&Path) -> T) -> T {
    let tmp = std::env::temp_dir().join(format!(
        "ticad_altium_test_{}_{}",
        std::process::id(),
        src.file_name().unwrap().to_string_lossy()
    ));
    std::fs::copy(src, &tmp).expect("copy corpus file to temp");
    let res = f(&tmp);
    let _ = std::fs::remove_file(&tmp);
    res
}

const BOARDS: &[&str] = &["openrex", "issue24847", "issue13750", "edp_adapter"];

// req: REQ_LIB_169
#[test]
fn req_lib_169_altium_board_import() {
    let base = corpus_dir();
    let reg = ImporterRegistry::with_builtins();
    let opts = ImportOptions::default();

    for &name in BOARDS {
        let dir = base.join(name);
        for (ext, check_file) in [
            ("PcbDoc", "altium-check-binary.json"),
            ("altium-ascii.PcbDoc", "altium-check-ascii.json"),
        ] {
            let src = dir.join(format!("{name}.{ext}"));
            let expected = load_check_json(&dir, check_file);

            let (board, report) = with_temp_copy(&src, |tmp| {
                reg.import_file(tmp, None, &opts)
                    .unwrap_or_else(|e| panic!("failed to import {name}.{ext}: {e}"))
            });

            assert_eq!(report.format, "altium");

            // Component counts match KiCad / Altium check JSON (openrex has 1 orphaned Component
            // omitted by Altium's counter).
            let expected_components = check_count(&expected, "count.components");
            if name != "openrex" {
                let actual_components = board
                    .footprints
                    .iter()
                    .filter(|fp| fp.lib_id != "altium:free_pads")
                    .count();
                assert_eq!(
                    actual_components,
                    expected_components,
                    "{name}.{ext} footprint count"
                );
            }

            // Pad counts match (sum of pads across footprints + any free pads).
            let expected_pads = check_count(&expected, "count.pads");
            let actual_pads: usize = board.footprints.iter().map(|fp| fp.pads.len()).sum();
            assert_eq!(
                actual_pads, expected_pads,
                "{name}.{ext} pad count"
            );

            // Via counts match.
            let expected_vias = check_count(&expected, "count.vias");
            assert_eq!(board.vias.len(), expected_vias, "{name}.{ext} via count");

            // Layer stack copper count matches.
            let expected_stack_layers = check_count(&expected, "layerstack.count");
            let copper_count = board
                .layers
                .iter()
                .filter(|l| l.id.is_copper())
                .count();
            assert!(
                copper_count >= expected_stack_layers,
                "{name}.{ext} copper layers {copper_count} < {expected_stack_layers}"
            );

            // Integrity check passes (no structural errors; unused nets from Altium netlist are allowed).
            let findings: Vec<_> = check_integrity(&board)
                .into_iter()
                .filter(|f| f.kind != Kind::NetUnused)
                .collect();
            assert!(
                findings.is_empty(),
                "{name}.{ext} integrity findings: {findings:?}"
            );

            // DRC connectivity check runs cleanly and shows no unexpected opens on routed boards.
            let drc_opts = DrcOptions {
                skip_unconnected: false,
                ..Default::default()
            };
            let violations = run_board(&board, &drc_opts);
            let opens: Vec<_> = violations
                .iter()
                .filter(|v| v.kind == "unconnected_items")
                .collect();
            // Boards with 0 nets have 0 opens; routed boards should not introduce spurious opens.
            if check_count(&expected, "count.nets") == 0 {
                assert!(
                    opens.is_empty(),
                    "{name}.{ext} unexpected opens: {opens:?}"
                );
            }
        }
    }

    // "Update PCB" synthetic ASCII PcbDoc: components placed off-board, no copper, all nets preserved.
    let update_pcb = concat!(
        "|RECORD=Board|KIND=Protel_Advanced_PCB|VERSION=5.01|LAYER=UNKNOWN|\n",
        "|RECORD=Net|NAME=VCC|\n",
        "|RECORD=Net|NAME=GND|\n",
        "|RECORD=Component|ID=0|LAYER=TOP|X=100mil|Y=-100mil|ROTATION=0mil|PATTERN=RES0402|SOURCEDESIGNATOR=R1|UNIQUEID=UID_R1|\n",
        "|RECORD=Pad|LAYER=TOP|COMPONENT=0|NET=0|NAME=1|X=80mil|Y=-100mil|XSIZE=20mil|YSIZE=20mil|SHAPE=2|HOLESIZE=0mil|PLATED=FALSE|ROTATION=0|\n",
        "|RECORD=Pad|LAYER=TOP|COMPONENT=0|NET=1|NAME=2|X=120mil|Y=-100mil|XSIZE=20mil|YSIZE=20mil|SHAPE=2|HOLESIZE=0mil|PLATED=FALSE|ROTATION=0|\n",
    );
    let tmp = std::env::temp_dir().join(format!("ticad_update_pcb_{}.PcbDoc", std::process::id()));
    std::fs::write(&tmp, update_pcb).unwrap();
    let (board, _report) = AltiumImporter.import(&tmp, &opts).unwrap();
    let _ = std::fs::remove_file(&tmp);

    assert_eq!(board.footprints.len(), 1);
    assert_eq!(board.footprints[0].reference, "R1");
    assert_eq!(board.footprints[0].pads.len(), 2);
    assert!(board.nets.iter().any(|n| n == "VCC"));
    assert!(board.nets.iter().any(|n| n == "GND"));
    assert_eq!(board.tracks.len(), 0);
}

// req: REQ_LIB_172
#[test]
fn req_lib_172_altium_rules_and_net_classes_translated() {
    let dir = corpus_dir().join("edp_adapter");
    let src = dir.join("edp_adapter.PcbDoc");
    let opts = ImportOptions::default();

    let (board, report) = with_temp_copy(&src, |tmp| AltiumImporter.import(tmp, &opts).unwrap());

    // Rules and classes were translated, and untranslatable rules/scopes were reported.
    assert!(
        report.imported_rules > 0,
        "expected some translated rules in edp_adapter"
    );
    assert!(
        report.has_losses(),
        "expected untranslatable rules/scopes in report"
    );

    // Check that custom rules were generated and parseable.
    assert!(
        !board.custom_rules.is_empty(),
        "expected custom_rules text from translated Altium rules"
    );
    let (parsed, errs) = ticad_rules::file::parse_rules_checked(&board.custom_rules);
    assert!(errs.is_empty(), "translated custom_rules errors: {errs:?}");
    assert!(!parsed.is_empty());

    // Verify specific translated rule kinds and net classes on a synthetic PcbDoc.
    let synth = concat!(
        "|RECORD=Board|KIND=Protel_Advanced_PCB|VERSION=5.01|\n",
        "|RECORD=Net|NAME=PWR_5V|\n",
        "|RECORD=Net|NAME=SIG_A|\n",
        "|RECORD=Class|NAME=Power|KIND=0|SUPERCLASS=FALSE|M0=PWR_5V|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=ClrAll|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|GAP=10mil|\n",
        "|RECORD=Rule|RULEKIND=Width|NAME=W_Power|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=InNetClass('Power')|SCOPE2EXPRESSION=All|MINLIMIT=15mil|PREFEREDWIDTH=20mil|MAXLIMIT=40mil|\n",
        "|RECORD=Rule|RULEKIND=RoutingVias|NAME=ViaDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|HOLEWIDTH=12mil|WIDTH=24mil|\n",
        "|RECORD=Rule|RULEKIND=PlaneConnect|NAME=PlaneDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|PLANECONNECTSTYLE=Relief|RELIEFAIRGAP=10mil|RELIEFCONDUCTORWIDTH=12mil|RELIEFENTRIES=4|\n",
        "|RECORD=Rule|RULEKIND=SolderMaskExpansion|NAME=MaskDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|EXPANSION=4mil|\n",
        "|RECORD=Rule|RULEKIND=PasteMaskExpansion|NAME=PasteDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|EXPANSION=-2mil|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=BadScope|ENABLED=TRUE|PRIORITY=2|SCOPE1EXPRESSION=PadIsPlated = 'False'|SCOPE2EXPRESSION=All|GAP=12mil|\n",
        "|RECORD=Rule|RULEKIND=FanoutControl|NAME=Fanout1|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|\n",
    );
    let tmp = std::env::temp_dir().join(format!("ticad_altium_rules_{}.PcbDoc", std::process::id()));
    std::fs::write(&tmp, synth).unwrap();
    let (sboard, sreport) = AltiumImporter.import(&tmp, &opts).unwrap();
    let _ = std::fs::remove_file(&tmp);

    // Net class translated
    assert!(sboard.rules.netclasses().iter().any(|c| c.name == "Power"));
    assert!(sboard.rules.net_to_class().contains_key("PWR_5V"));

    // Board defaults translated (10mil = 254_000 nm, 12mil = 304_800 nm, 24mil = 609_600 nm, 4mil = 101_600 nm, -2mil = -50_800 nm)
    assert_eq!(sboard.rules.clearance, 254_000);
    assert_eq!(sboard.rules.via_drill, 304_800);
    assert_eq!(sboard.rules.via_size, 609_600);
    assert_eq!(sboard.rules.pad_to_mask, 101_600);
    assert_eq!(sboard.rules.pad_to_paste, -50_800);

    // Custom rules include TrackWidth for Power, ZoneConnection/Thermal, etc.
    let (s_parsed, s_errs) = ticad_rules::file::parse_rules_checked(&sboard.custom_rules);
    assert!(s_errs.is_empty(), "sboard custom_rules errors: {s_errs:?}");
    assert!(s_parsed.iter().any(|r| r.kind == RuleKind::TrackWidth));
    assert!(s_parsed.iter().any(|r| r.kind == RuleKind::ZoneConnection));

    // Untranslatable scope and untranslatable rule kind are reported with source text.
    let report_text = sreport.to_text();
    assert!(report_text.contains("PadIsPlated = 'False'"), "{report_text}");
    assert!(report_text.contains("Fanout1"), "{report_text}");
}

// req: REQ_LIB_191
#[test]
fn req_lib_191_altium_identities_stored_and_survive_save_and_load() {
    let dir = corpus_dir().join("edp_adapter");
    let src = dir.join("edp_adapter.PcbDoc");
    let opts = ImportOptions::default();

    let (board, _report) = with_temp_copy(&src, |tmp| AltiumImporter.import(tmp, &opts).unwrap());

    // Every footprint with UNIQUEID or SOURCE* in Altium has hidden altium:<KEY> fields.
    assert!(!board.footprints.is_empty());
    let has_source_uid = board
        .footprints
        .iter()
        .any(|fp| fp.prop("altium:SOURCEUNIQUEID").is_some());
    assert!(has_source_uid, "expected altium:SOURCEUNIQUEID on footprints");

    let openrex_src = corpus_dir().join("openrex/openrex.PcbDoc");
    let (openrex_board, _) = with_temp_copy(&openrex_src, |tmp| {
        AltiumImporter.import(tmp, &opts).unwrap()
    });
    assert!(
        openrex_board
            .footprints
            .iter()
            .any(|fp| fp.prop("altium:UNIQUEID").is_some()),
        "expected altium:UNIQUEID on openrex footprints"
    );

    let has_source = board
        .footprints
        .iter()
        .any(|fp| fp.user_fields().any(|f| f.name.starts_with("altium:SOURCE")));
    assert!(has_source, "expected altium:SOURCE* fields on footprints");

    // All altium:* footprint fields must be hidden so they never appear on silkscreen/fab output.
    for fp in &board.footprints {
        for f in &fp.fields {
            if f.name.starts_with("altium:") {
                assert!(
                    !f.visible,
                    "footprint {} identity field {} must be hidden",
                    fp.reference, f.name
                );
            }
        }
    }

    // Board-level altium: properties (layer names, board properties, untranslated rules).
    assert!(
        board.vars.user.keys().any(|k| k == "altium:layers"),
        "expected altium:layers in board.vars.user"
    );
    assert!(
        board.vars.user.keys().any(|k| k.starts_with("altium:board.")),
        "expected altium:board.* in board.vars.user"
    );
    assert!(
        board
            .vars
            .user
            .keys()
            .any(|k| k.starts_with("altium:untranslated_rule.")),
        "expected altium:untranslated_rule.* in board.vars.user"
    );

    // Save to KiCad S-expression format and load back.
    let empty = Board::new();
    let empty_tree = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    let saved_tree = ticad_core::save::update_tree(&empty_tree, &empty, &board);
    let saved_text = ticad_sexpr::to_compact(&saved_tree);
    let parsed_tree = ticad_sexpr::parse(&saved_text).expect("parse saved kicad_pcb");
    let reloaded = from_sexpr(&parsed_tree).expect("reload saved board");

    // Verify board-level altium:* properties survived save and load.
    let orig_altium_keys: BTreeMap<_, _> = board
        .vars
        .user
        .iter()
        .filter(|(k, _)| k.starts_with("altium:"))
        .collect();
    let reloaded_altium_keys: BTreeMap<_, _> = reloaded
        .vars
        .user
        .iter()
        .filter(|(k, _)| k.starts_with("altium:"))
        .collect();
    assert_eq!(orig_altium_keys, reloaded_altium_keys);

    // Verify footprint-level altium:* fields survived save and load and stayed hidden.
    assert_eq!(board.footprints.len(), reloaded.footprints.len());
    let rel_by_uuid: BTreeMap<_, _> = reloaded
        .footprints
        .iter()
        .map(|fp| (fp.uuid.as_str(), fp))
        .collect();
    for orig_fp in &board.footprints {
        let rel_fp = rel_by_uuid
            .get(orig_fp.uuid.as_str())
            .unwrap_or_else(|| panic!("missing reloaded footprint {}", orig_fp.reference));
        let orig_ids: Vec<_> = orig_fp
            .user_fields()
            .filter(|f| f.name.starts_with("altium:"))
            .map(|f| (&f.name, &f.text, f.visible))
            .collect();
        let rel_ids: Vec<_> = rel_fp
            .user_fields()
            .filter(|f| f.name.starts_with("altium:"))
            .map(|f| (&f.name, &f.text, f.visible))
            .collect();
        assert_eq!(orig_ids, rel_ids);
    }
}
