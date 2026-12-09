//! Integration tests for T4.016: Importer trait, translation report, layer mapping, and
//! moved stage 2 third-party netlist readers.

use std::path::{Path, PathBuf};
use ticad_interop::import::layermap::{auto_map, ForeignLayer, LayerFunction, LayerMap};
use ticad_interop::import::netlist::read_ascii::parse_ascii;
use ticad_interop::import::netlist::read_telesis::parse_telesis;
use ticad_interop::import::{ImportError, ImportOptions, ImportReport, Importer, ImporterRegistry};
use ticad_interop::loss::LossKind;
use ticad_model::integrity::check_integrity;
use ticad_model::{Board, LayerId};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-interop-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

// req: REQ_LIB_170
#[test]
fn req_lib_170_report_lists_untranslated_items_and_rules() {
    let d = Scratch::new("req_lib_170");
    let board_file = d.join("sample.tiny");
    let content = "\
#!ticad-test-board v1
layer TopLayer TopCopper
layer BottomLayer BottomCopper
net GND
track TopLayer 0 0 10 0 0.25 GND
keepout 1 1 5 5 courtyard_keepout_unsupported
spiral_inductor L1 5 5
rule matched_length_group_A unsupported high-speed rule
";
    std::fs::write(&board_file, content).unwrap();

    let reg = ImporterRegistry::with_builtins();
    let (board, report) = reg
        .import_file(&board_file, None, &ImportOptions::default())
        .expect("import should succeed");

    // Imported board must pass ARCH_CORE_007 integrity check.
    let findings = check_integrity(&board);
    assert!(
        findings.is_empty(),
        "imported board failed integrity check: {findings:?}"
    );
    assert_eq!(board.tracks.len(), 1);

    // Report cannot be empty when items were dropped, and must list all 3 losses with locations.
    assert!(report.has_losses());
    assert_eq!(report.loss_count(), 3);
    assert_eq!(report.log().object_count(), 2);
    assert_eq!(report.log().rule_count(), 1);

    let entries = report.entries();
    assert_eq!(entries[0].kind, LossKind::DroppedObject);
    assert_eq!(entries[0].item, "keepout");
    assert_eq!(entries[0].location.line, Some(6));
    assert!(entries[0].location.file.is_some());

    assert_eq!(entries[1].kind, LossKind::DroppedObject);
    assert_eq!(entries[1].item, "spiral_inductor");
    assert_eq!(entries[1].location.line, Some(7));

    assert_eq!(entries[2].kind, LossKind::DroppedRule);
    assert_eq!(entries[2].item, "matched_length_group_A");
    assert_eq!(entries[2].location.line, Some(8));

    let text = report.to_text();
    assert!(!text.is_empty());
    assert!(text.contains("keepout"));
    assert!(text.contains("spiral_inductor"));
    assert!(text.contains("matched_length_group_A"));
    assert!(text.contains(":6"));
    assert!(text.contains(":7"));
    assert!(text.contains(":8"));

    let csv = report.to_csv();
    let csv_lines: Vec<&str> = csv.lines().collect();
    assert_eq!(csv_lines.len(), 4);
    assert_eq!(csv_lines[0], "kind,item,location,reason");
    assert!(csv_lines[1].starts_with("dropped_object,keepout,"));
    assert!(csv_lines[2].starts_with("dropped_object,spiral_inductor,"));
    assert!(csv_lines[3].starts_with("dropped_rule,matched_length_group_A,"));
}

#[test]
fn layermap_auto_matches_by_function() {
    let foreign = vec![
        ForeignLayer::new("L_CUSTOM_TOP").with_function(LayerFunction::TopCopper),
        ForeignLayer::new("L_CUSTOM_BOT").with_function(LayerFunction::BottomCopper),
        ForeignLayer::new("L_CUSTOM_IN1").with_function(LayerFunction::InnerCopper(1)),
        ForeignLayer::new("L_CUSTOM_OUT").with_function(LayerFunction::Outline),
        ForeignLayer::new("TopOverlay"),
        ForeignLayer::new("BottomSolder"),
        ForeignLayer::new("MechA").with_function(LayerFunction::Mechanical),
        ForeignLayer::new("MechB").with_function(LayerFunction::Mechanical),
    ];

    let map = auto_map(&foreign);
    assert_eq!(map.resolve("L_CUSTOM_TOP"), Some(LayerId::F_CU));
    assert_eq!(map.resolve("L_CUSTOM_BOT"), Some(LayerId::B_CU));
    assert_eq!(map.resolve("L_CUSTOM_IN1"), Some(LayerId::inner(1)));
    assert_eq!(map.resolve("L_CUSTOM_OUT"), Some(LayerId::EDGE_CUTS));
    assert_eq!(map.resolve("TopOverlay"), Some(LayerId::F_SILKS));
    assert_eq!(map.resolve("BottomSolder"), Some(LayerId::B_MASK));

    let ma = map.resolve("MechA").expect("MechA mapped");
    let mb = map.resolve("MechB").expect("MechB mapped");
    assert_ne!(ma, mb, "distinct mechanical layers must not collide");

    // Explicit LayerMap spec parsing and override behavior.
    let overrides = LayerMap::parse_spec("L_CUSTOM_TOP=B.Cu,TopOverlay=-").unwrap();
    let mut merged = map.clone();
    merged.apply_overrides(&overrides);
    assert_eq!(merged.resolve("L_CUSTOM_TOP"), Some(LayerId::B_CU));
    assert!(merged.is_dropped("TopOverlay"));
    assert_eq!(merged.resolve("TopOverlay"), None);
}

#[test]
fn import_probe_selects_importer_by_content() {
    struct AlphaImporter;
    impl Importer for AlphaImporter {
        fn id(&self) -> &'static str {
            "alpha"
        }
        fn name(&self) -> &'static str {
            "Alpha Format"
        }
        fn probe(&self, head: &[u8]) -> bool {
            head.starts_with(b"ALPHA_MAGIC")
        }
        fn import(
            &self,
            _path: &Path,
            _options: &ImportOptions,
        ) -> Result<(Board, ImportReport), ImportError> {
            Ok((Board::new(), ImportReport::new("alpha")))
        }
    }

    let mut reg = ImporterRegistry::with_builtins();
    reg.register(Box::new(AlphaImporter));

    let d = Scratch::new("probe");
    let tiny_path = d.join("no_ext_tiny");
    std::fs::write(&tiny_path, "#!ticad-test-board v1\nnet VCC\n").unwrap();
    let alpha_path = d.join("no_ext_alpha");
    std::fs::write(&alpha_path, "ALPHA_MAGIC\n").unwrap();
    let unknown_path = d.join("unknown.bin");
    std::fs::write(&unknown_path, "RANDOM_BYTES\n").unwrap();

    let picked_tiny = reg.probe_file(&tiny_path).unwrap().expect("tiny matched");
    assert_eq!(picked_tiny.id(), "tiny");

    let picked_alpha = reg.probe_file(&alpha_path).unwrap().expect("alpha matched");
    assert_eq!(picked_alpha.id(), "alpha");

    assert!(reg.probe_file(&unknown_path).unwrap().is_none());
}

#[test]
fn stage_2_netlist_format_tests_pass_from_interop() {
    let ascii = "\
*PADS-PCB*
*PART*
R1 Custom:FP_2PAD 10k
C1 Custom:FP_2PAD 100nF
*NET*
*SIGNAL* VCC
R1.1 C1.1
*SIGNAL* GND
R1.2 C1.2
*END*
";
    let telesis = "\
$PACKAGES
Custom:FP_2PAD! 10k; R1
Custom:FP_2PAD! 100nF; C1
$NETS
VCC; R1.1,
     C1.1
GND; R1.2 C1.2
$END
";
    let nl_a = parse_ascii(ascii).expect("parse_ascii");
    let nl_t = parse_telesis(telesis).expect("parse_telesis");
    assert_eq!(nl_a.comps.len(), 2);
    assert_eq!(nl_t.comps.len(), 2);
    assert_eq!(nl_a.pins, nl_t.pins);
    assert_eq!(nl_a.pins.get(&("R1".into(), "1".into())).map(String::as_str), Some("VCC"));
    assert_eq!(nl_t.pins.get(&("C1".into(), "2".into())).map(String::as_str), Some("GND"));
}
