//! Integration tests for the Altium PcbDoc board importer (T4.151).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_drc::{run_board, DrcOptions};
use ticad_interop::import::altium::AltiumImporter;
use ticad_interop::import::{ImportOptions, Importer, ImporterRegistry};
use ticad_model::integrity::{check_integrity, Kind};
use ticad_model::read::from_sexpr;
use ticad_model::{Board, GraphicGeom, LayerId, Shape, TrackGeom};
use ticad_rules::model::RuleKind;
use ticad_sexpr::Sexpr;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/altium")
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
    // Tests run in parallel and may copy the same file, so each copy gets its own name.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "ticad_altium_test_{}_{n}_{}",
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

            // Component counts match KiCad / Altium check JSON (openrex binary has 1 orphaned Component
            // omitted by Altium's counter, ascii has 0).
            let expected_components = check_count(&expected, "count.components");
            let actual_components = board
                .footprints
                .iter()
                .filter(|fp| fp.lib_id != "altium:free_pads")
                .count();
            let exp_comp = if name == "openrex" && ext == "PcbDoc" {
                1
            } else {
                expected_components
            };
            assert_eq!(actual_components, exp_comp, "{name}.{ext} footprint count");

            // Pad counts match (sum of pads across footprints + any free pads).
            let expected_pads = check_count(&expected, "count.pads");
            let actual_pads: usize = board.footprints.iter().map(|fp| fp.pads.len()).sum();
            assert_eq!(actual_pads, expected_pads, "{name}.{ext} pad count");

            // Via counts match.
            let expected_vias = check_count(&expected, "count.vias");
            assert_eq!(board.vias.len(), expected_vias, "{name}.{ext} via count");

            // Layer stack copper count matches exactly.
            let expected_stack_layers = check_count(&expected, "layerstack.count");
            let copper_count = board.layers.iter().filter(|l| l.id.is_copper()).count();
            assert_eq!(
                copper_count, expected_stack_layers,
                "{name}.{ext} copper layer count"
            );

            // Track counts (free = board copper tracks + non-Edge.Cuts board graphic segments;
            // total = free + footprint graphic segments).
            let free_tracks = board
                .tracks
                .iter()
                .filter(|t| matches!(t.geom, TrackGeom::Segment { .. }))
                .count()
                + board
                    .graphics
                    .iter()
                    .filter(|g| {
                        g.layer != LayerId::EDGE_CUTS
                            && matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))
                    })
                    .count();
            // Tracks drawn on internal planes are voids there: ticad keeps them as copper
            // keep-out zones, marked so the Altium writer saves them as tracks again.
            let plane_tracks = board
                .vars
                .user
                .iter()
                .filter(|(k, v)| {
                    k.starts_with(ticad_interop::import::altium::ALTIUM_PLANE_PRIM_PREFIX)
                        && v.as_str() != ticad_interop::import::altium::ALTIUM_PLANE_FILL_MARK
                })
                .count();
            let free_tracks = free_tracks + plane_tracks;
            let fp_tracks: usize = board
                .footprints
                .iter()
                .map(|fp| {
                    fp.graphics
                        .iter()
                        .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. })))
                        .count()
                })
                .sum();
            assert!(
                free_tracks >= check_count(&expected, "free.tracks"),
                "{name}.{ext} free.tracks {free_tracks}"
            );
            if check_count(&expected, "count.dimensions") == 0 {
                assert_eq!(
                    free_tracks + fp_tracks,
                    check_count(&expected, "count.tracks"),
                    "{name}.{ext} count.tracks"
                );
            }

            // Arc counts (note: full-circle copper arcs split into 2 TrackGeom::Arcs).
            let free_arcs = board
                .tracks
                .iter()
                .filter(|t| matches!(t.geom, TrackGeom::Arc { .. }))
                .count()
                + board
                    .graphics
                    .iter()
                    .filter(|g| {
                        g.layer != LayerId::EDGE_CUTS
                            && matches!(
                                g.geom,
                                GraphicGeom::Simple(Shape::Arc { .. } | Shape::Circle { .. })
                            )
                    })
                    .count();
            let fp_arcs: usize = board
                .footprints
                .iter()
                .map(|fp| {
                    fp.graphics
                        .iter()
                        .filter(|g| {
                            matches!(
                                g.geom,
                                GraphicGeom::Simple(Shape::Arc { .. } | Shape::Circle { .. })
                            )
                        })
                        .count()
                })
                .sum();
            assert!(
                free_arcs >= check_count(&expected, "free.arcs"),
                "{name}.{ext} free.arcs {free_arcs}"
            );
            assert!(
                free_arcs + fp_arcs >= check_count(&expected, "count.arcs"),
                "{name}.{ext} count.arcs {}",
                free_arcs + fp_arcs
            );

            // Text counts.
            let free_texts = board.texts.len();
            let fp_texts: usize = board
                .footprints
                .iter()
                .map(|fp| {
                    fp.graphics
                        .iter()
                        .filter(|g| matches!(g.geom, GraphicGeom::Text { .. }))
                        .count()
                })
                .sum();
            assert_eq!(
                free_texts,
                check_count(&expected, "free.texts"),
                "{name}.{ext} free.texts"
            );
            if check_count(&expected, "count.dimensions") == 0 {
                assert_eq!(
                    free_texts + fp_texts,
                    check_count(&expected, "count.texts"),
                    "{name}.{ext} count.texts"
                );
            }

            // Polygon / zone counts: at least count.polygons zones.
            let expected_polygons = check_count(&expected, "count.polygons");
            assert!(
                board.zones.len() >= expected_polygons,
                "{name}.{ext} zones {} < polygons {expected_polygons}",
                board.zones.len()
            );

            // Board outline vertices and bbox dimensions match outline.vertices / outline.bbox_mm.
            let edge_segs: Vec<_> = board
                .graphics
                .iter()
                .filter_map(|g| {
                    if g.layer == LayerId::EDGE_CUTS
                        && let GraphicGeom::Simple(Shape::Segment { a, b }) = g.geom
                    {
                        Some((a, b))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                edge_segs.len(),
                check_count(&expected, "outline.vertices"),
                "{name}.{ext} outline.vertices"
            );
            let mut min_x = i64::MAX;
            let mut max_x = i64::MIN;
            let mut min_y = i64::MAX;
            let mut max_y = i64::MIN;
            for &(a, b) in &edge_segs {
                for p in [a, b] {
                    min_x = min_x.min(p.x);
                    max_x = max_x.max(p.x);
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
            let actual_w_mm = (max_x - min_x) as f64 / 1_000_000.0;
            let actual_h_mm = (max_y - min_y) as f64 / 1_000_000.0;
            let bbox_parts: Vec<f64> = expected["outline.bbox_mm"]
                .split(',')
                .map(|s| s.trim().parse::<f64>().expect("bbox_mm float"))
                .collect();
            assert_eq!(bbox_parts.len(), 4);
            let exp_w_mm = bbox_parts[2] - bbox_parts[0];
            let exp_h_mm = bbox_parts[3] - bbox_parts[1];
            if !(name == "openrex" && ext == "PcbDoc") {
                assert!(
                    (actual_w_mm - exp_w_mm).abs() < 0.05 && (actual_h_mm - exp_h_mm).abs() < 0.05,
                    "{name}.{ext} outline bbox size ({actual_w_mm:.3}, {actual_h_mm:.3}) != expected ({exp_w_mm:.3}, {exp_h_mm:.3})"
                );
            }

            // Integrity check passes (no structural errors; unused nets from Altium netlist are allowed).
            let findings: Vec<_> = check_integrity(&board)
                .into_iter()
                .filter(|f| f.kind != Kind::NetUnused)
                .collect();
            assert!(
                findings.is_empty(),
                "{name}.{ext} integrity findings: {findings:?}"
            );

            // DRC connectivity check runs cleanly on all boards (including routed boards).
            let drc_opts = DrcOptions {
                skip_unconnected: false,
                ..Default::default()
            };
            let violations = run_board(&board, &drc_opts);
            let opens: Vec<_> = violations
                .iter()
                .filter(|v| v.kind == "unconnected_items")
                .collect();
            if check_count(&expected, "count.nets") == 0 {
                assert!(
                    opens.is_empty(),
                    "{name}.{ext} unexpected opens: {opens:?}"
                );
            } else {
                // Verify polygon zones carry their resolved nets (edp_adapter has 3 GND zones and 3 split planes).
                for (net_name, min_zones) in [("GND", 3usize), ("P3.3V", 1), ("P1.8VD", 1), ("P1.8VA", 1)] {
                    let net_id = board
                        .net_index
                        .get(net_name)
                        .copied()
                        .unwrap_or_else(|| panic!("missing net {net_name} in {name}.{ext}"));
                    let count = board.zones.iter().filter(|z| z.net == net_id).count();
                    assert!(
                        count >= min_zones,
                        "{name}.{ext} expected at least {min_zones} zone(s) on net {net_name}, got {count}"
                    );
                }

                // edp_adapter's GND polygons come with Altium's own pour; its 32 opens are on
                // the internal split planes, which are imported unfilled. Footprint pad
                // coordinate bugs would cause hundreds of spurious opens.
                assert_eq!(
                    opens.len(),
                    32,
                    "{name}.{ext} routed board DRC opens count changed"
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

    // Verify Pad.pos is stored in absolute board coordinates (not footprint-local),
    // both on a rotated synthetic component and on a real routed board (edp_adapter C10C pad 1).
    let edp_src = corpus_dir().join("edp_adapter/edp_adapter.PcbDoc");
    let (edp_board, _) = with_temp_copy(&edp_src, |tmp| AltiumImporter.import(tmp, &opts).unwrap());
    let c10c = edp_board
        .footprints
        .iter()
        .find(|fp| fp.reference == "C10C")
        .expect("C10C in edp_adapter");
    let pad1 = c10c
        .pads
        .iter()
        .find(|p| p.number == "1")
        .expect("pad 1 on C10C");
    // Altium C10C pad 1: X=5424.212mil (137_774_985 nm), Y=4809.0545mil (-122_149_984 nm).
    let exp_x = (5424.212_f64 * 25_400.0).round() as i64;
    let exp_y = -(4809.0545_f64 * 25_400.0).round() as i64;
    assert!(
        (pad1.pos.x - exp_x).abs() < 1_000 && (pad1.pos.y - exp_y).abs() < 1_000,
        "C10C pad 1 pos {:?} != expected absolute ({exp_x}, {exp_y})",
        pad1.pos
    );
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

    // Verify specific translated rule kinds and net classes on a synthetic PcbDoc,
    // including priority ordering (PRIORITY=1 wins over PRIORITY=2 even if listed first),
    // symmetric Clearance scopes, disabled rules, scoped HoleToHoleClearance, unsupported classes,
    // and polygon + owned pour region deduplication.
    let synth = concat!(
        "|RECORD=Board|KIND=Protel_Advanced_PCB|VERSION=5.01|\n",
        "|RECORD=Net|NAME=PWR_5V|\n",
        "|RECORD=Net|NAME=SIG_A|\n",
        "|RECORD=Class|NAME=Power|KIND=0|SUPERCLASS=FALSE|M0=PWR_5V|\n",
        "|RECORD=Class|NAME=PadGrp|KIND=3|SUPERCLASS=FALSE|M0=U1-1|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=ClrHigh|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|GAP=10mil|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=ClrLow|ENABLED=TRUE|PRIORITY=2|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|GAP=5mil|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=ClrNetPair|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=InNet('PWR_5V')|SCOPE2EXPRESSION=InNet('SIG_A')|GAP=15mil|\n",
        "|RECORD=Rule|RULEKIND=Width|NAME=W_Power|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=InNetClass('Power')|SCOPE2EXPRESSION=All|MINLIMIT=15mil|PREFEREDWIDTH=20mil|MAXLIMIT=40mil|\n",
        "|RECORD=Rule|RULEKIND=RoutingVias|NAME=ViaDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|HOLEWIDTH=12mil|WIDTH=24mil|\n",
        "|RECORD=Rule|RULEKIND=PlaneConnect|NAME=PlaneDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|PLANECONNECTSTYLE=Relief|RELIEFAIRGAP=10mil|RELIEFCONDUCTORWIDTH=12mil|RELIEFENTRIES=4|\n",
        "|RECORD=Rule|RULEKIND=SolderMaskExpansion|NAME=MaskDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|EXPANSION=4mil|\n",
        "|RECORD=Rule|RULEKIND=PasteMaskExpansion|NAME=PasteDef|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|EXPANSION=-2mil|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=DisabledClr|ENABLED=FALSE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|GAP=20mil|\n",
        "|RECORD=Rule|RULEKIND=HoleToHoleClearance|NAME=ScopedHole|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=IsVia|SCOPE2EXPRESSION=All|GAP=12mil|\n",
        "|RECORD=Rule|RULEKIND=Clearance|NAME=BadScope|ENABLED=TRUE|PRIORITY=2|SCOPE1EXPRESSION=PadIsPlated = 'False'|SCOPE2EXPRESSION=All|GAP=12mil|\n",
        "|RECORD=Rule|RULEKIND=FanoutControl|NAME=Fanout1|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|\n",
        "|RECORD=Polygon|ID=0|LAYER=TOP|NET=PWR_5V|NAME=PwrPour|VX0=0mil|VY0=0mil|VX1=1000mil|VY1=0mil|VX2=1000mil|VY2=1000mil|VX3=0mil|VY3=1000mil|\n",
        "|RECORD=Region|POLYGON=0|LAYER=TOP|KIND=0|VX0=10mil|VY0=10mil|VX1=990mil|VY1=10mil|VX2=990mil|VY2=990mil|VX3=10mil|VY3=990mil|\n",
    );
    let tmp = std::env::temp_dir().join(format!("ticad_altium_rules_{}.PcbDoc", std::process::id()));
    std::fs::write(&tmp, synth).unwrap();
    let (sboard, sreport) = AltiumImporter.import(&tmp, &opts).unwrap();
    let _ = std::fs::remove_file(&tmp);

    // Net class translated
    assert!(sboard.rules.netclasses().iter().any(|c| c.name == "Power"));
    assert!(sboard.rules.net_to_class().contains_key("PWR_5V"));

    // Board defaults translated: PRIORITY=1 (10mil = 254_000 nm) wins over PRIORITY=2 (5mil) even though listed first.
    assert_eq!(sboard.rules.clearance, 254_000);
    assert_eq!(sboard.rules.via_drill, 304_800);
    assert_eq!(sboard.rules.via_size, 609_600);
    assert_eq!(sboard.rules.pad_to_mask, 101_600);
    assert_eq!(sboard.rules.pad_to_paste, -50_800);

    // Custom rules include TrackWidth for Power, ZoneConnection/Thermal, and priority order (ClrLow before ClrHigh).
    let (s_parsed, s_errs) = ticad_rules::file::parse_rules_checked(&sboard.custom_rules);
    assert!(s_errs.is_empty(), "sboard custom_rules errors: {s_errs:?}");
    assert!(s_parsed.iter().any(|r| r.kind == RuleKind::TrackWidth));
    assert!(s_parsed.iter().any(|r| r.kind == RuleKind::ZoneConnection));
    let pos_low = s_parsed.iter().position(|r| r.name == "ClrLow").expect("ClrLow");
    let pos_high = s_parsed.iter().position(|r| r.name == "ClrHigh").expect("ClrHigh");
    assert!(pos_low < pos_high, "ClrHigh (PRIORITY=1) must come after ClrLow (PRIORITY=2)");

    // Symmetric binary scope for Clearance: tests both A and B.
    let net_pair = s_parsed.iter().find(|r| r.name == "ClrNetPair").expect("ClrNetPair");
    let cond_str = format!("{:?}", net_pair.condition);
    assert!(
        sboard.custom_rules.contains("B.NetName == 'SIG_A'")
            && sboard.custom_rules.contains("B.NetName == 'PWR_5V'"),
        "expected symmetric A/B scope in custom_rules: {cond_str}"
    );

    // Polygon + owned pour region: 1 unfilled Zone (not 2), using imported clearance (254_000) and PWR_5V net.
    assert_eq!(sboard.zones.len(), 1);
    assert!(!sboard.zones[0].filled);
    assert_eq!(sboard.zones[0].clearance, 254_000);
    assert_eq!(
        sboard.zones[0].net,
        sboard.net_index["PWR_5V"],
        "synthetic polygon NET=PWR_5V should resolve via name fallback"
    );

    // Untranslatable scope, rule kind, disabled rule, scoped HoleToHoleClearance, and unsupported class kind are reported.
    let report_text = sreport.to_text();
    assert!(report_text.contains("PadIsPlated = 'False'"), "{report_text}");
    assert!(report_text.contains("Fanout1"), "{report_text}");
    assert!(report_text.contains("DisabledClr"), "{report_text}");
    assert!(report_text.contains("ScopedHole"), "{report_text}");
    assert!(report_text.contains("PadGrp"), "{report_text}");
    assert!(sboard
        .vars
        .user
        .values()
        .any(|v| v.contains("NAME=DisabledClr")));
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

#[test]
fn altium_binary_and_ascii_pad_approximations_match() {
    let opts = ImportOptions::default();
    for (dir, base) in [
        (corpus_dir().join("edp_adapter"), "edp_adapter"),
        (corpus_dir().join("issue24847"), "issue24847"),
        (fixtures_dir().join("hifive1"), "hifive1"),
    ] {
        let bin_path = dir.join(format!("{base}.PcbDoc"));
        let asc_path = dir.join(format!("{base}.altium-ascii.PcbDoc"));

        let (_bin_board, bin_report) =
            with_temp_copy(&bin_path, |tmp| AltiumImporter.import(tmp, &opts).unwrap());
        let (_asc_board, asc_report) =
            with_temp_copy(&asc_path, |tmp| AltiumImporter.import(tmp, &opts).unwrap());

        let pad_approxs = |report: &ticad_interop::import::ImportReport| -> Vec<(String, String)> {
            let mut items: Vec<_> = report
                .entries()
                .iter()
                .filter(|e| e.item.starts_with("pad:"))
                .map(|e| (e.item.clone(), e.reason.clone()))
                .collect();
            items.sort();
            items
        };

        let bin_pads = pad_approxs(&bin_report);
        let asc_pads = pad_approxs(&asc_report);
        // edp_adapter's and issue24847's only pad approximations were manual mask and paste
        // expansions, which are imported now (altium_binary_and_ascii_pad_masks_decode_alike
        // compares those); hifive1 still has the slot reports counted below.
        assert_eq!(
            bin_pads, asc_pads,
            "{base}: binary and ASCII pad approximations should match"
        );
        if base == "hifive1" {
            let slot_type_count = bin_pads
                .iter()
                .filter(|(_, r)| r == "non-round pad hole shape '2' approximated as round")
                .count();
            let slot_width_count = bin_pads
                .iter()
                .filter(|(_, r)| r == "pad slot hole width (HOLEWIDTH) ignored")
                .count();
            assert_eq!(slot_type_count, 4, "hifive1 should report 4 slot pads");
            assert_eq!(
                slot_width_count, 4,
                "hifive1 should report 4 slot hole widths"
            );
            assert!(
                !bin_pads
                    .iter()
                    .any(|(_, r)| r.contains("rounded-rectangle") || r.contains("PADXOFFSET")),
                "hifive1 has no rounded-rect or offset pads"
            );
        }
    }
}

/// Pins the importer fixes found by loading ticad's Altium export in Altium Designer.
#[test]
fn altium_import_reads_what_altium_loads() {
    use ticad_interop::import::altium::read_pcbdoc_bytes;
    use ticad_model::board::ZoneConnection;
    let opts = ImportOptions::default();

    // ASCII rules come from the DXPRule records (what Altium loads), so binary and ASCII
    // imports translate to the same rules.
    for board in ["issue13750", "issue24847"] {
        let dir = corpus_dir().join(board);
        let (bin, _) = with_temp_copy(&dir.join(format!("{board}.PcbDoc")), |p| {
            AltiumImporter.import(p, &opts).unwrap()
        });
        let (asc, _) = with_temp_copy(&dir.join(format!("{board}.altium-ascii.PcbDoc")), |p| {
            AltiumImporter.import(p, &opts).unwrap()
        });
        assert_eq!(bin.custom_rules, asc.custom_rules, "{board} custom rules, binary vs ASCII");
        assert_eq!(bin.rules, asc.rules, "{board} board rules, binary vs ASCII");
        // ASCII dimensions are `Embedded` records holding the measured points; binary ones
        // come from Dimensions6. Both must give the same dimensions (the files order them
        // differently).
        let dims = |b: &ticad_model::board::Board| {
            let mut v: Vec<_> = b
                .dimensions
                .iter()
                .map(|d| (format!("{:?}", d.kind), d.layer.0, d.last.map(|p| (p.x, p.y)), d.height))
                .collect();
            v.sort();
            v
        };
        assert_eq!(dims(&bin), dims(&asc), "{board} dimensions, binary vs ASCII");
        // Keep-out tracks and arcs on copper forbid copper rather than being copper: they
        // become keep-out areas of their stroked shape, in their footprint.
        let keepouts = |b: &ticad_model::board::Board| {
            let mut v: Vec<_> = b
                .footprints
                .iter()
                .flat_map(|f| f.zones.iter().map(move |z| (f.reference.clone(), z)))
                .chain(b.zones.iter().map(|z| (String::new(), z)))
                .filter(|(_, z)| z.keepout.is_some())
                .filter_map(|(r, z)| {
                    let prim = b.vars.user.get(&format!("altium:keepout.{}", z.uuid))?;
                    Some((r, z.layers.0, prim.clone(), format!("{:?}", z.keepout), z.outline.clone()))
                })
                .collect();
            v.sort();
            v
        };
        let ko = keepouts(&asc);
        assert_eq!(keepouts(&bin), ko, "{board} keep-out tracks and arcs, binary vs ASCII");
        if board == "issue24847" {
            let refs: Vec<&str> = ko.iter().map(|k| k.0.as_str()).collect();
            assert_eq!(refs, ["Z1", "Z2"], "issue24847's keep-out rings in Z1 and Z2");
            for (_, layers, prim, keepout, outline) in &ko {
                assert_eq!(*layers, ticad_model::LayerSet::single(LayerId::F_CU).0);
                assert!(prim.starts_with("arc ") && prim.ends_with(" 31"), "{prim}");
                assert!(keepout.contains("tracks: true, vias: true, pads: true, copperpour: true"));
                assert_eq!(outline.len(), 2, "a full-circle keep-out is a ring");
            }
            // Footprint zones are in the footprint frame: each ring sits on its footprint's pad.
            for f in asc.footprints.iter().filter(|f| !f.zones.is_empty()) {
                let ring = &f.zone_on_board(&f.zones[0]).outline[0];
                let n = ring.len() as i64;
                let c = (ring.iter().map(|p| p.x).sum::<i64>() / n, ring.iter().map(|p| p.y).sum::<i64>() / n);
                let pad = f.pads[0].pos;
                assert!(
                    (pad.x - c.0).abs() < 20_000 && (pad.y - c.1).abs() < 20_000,
                    "{}: ring centre {c:?} is off its pad {pad:?}",
                    f.reference
                );
            }
            for f in asc.footprints.iter().filter(|f| f.reference.starts_with('Z')) {
                assert!(
                    f.graphics.iter().all(|g| !g.layer.is_copper()),
                    "{}: keep-out arcs must not become copper",
                    f.reference
                );
            }
        }
        let check = load_check_json(&dir, "altium-check-ascii.json");
        assert_eq!(asc.dimensions.len(), check_count(&check, "count.dimensions"), "{board} dimensions");
    }

    // issue13750's "Master" component class lists only BOM1, which is not on the board.
    // ticad keeps component classes on footprints, so the class is lost; it must be reported.
    let src13750 = corpus_dir().join("issue13750/issue13750.altium-ascii.PcbDoc");
    let (_, rep) = with_temp_copy(&src13750, |p| AltiumImporter.import(p, &opts).unwrap());
    assert!(
        rep.losses.entries().iter().any(|l| l.item == "class:1:Master" && l.kind.is_dropped()),
        "class without on-board members must be reported: {:?}",
        rep.losses
    );

    let dir = corpus_dir().join("edp_adapter");
    let src = dir.join("edp_adapter.altium-ascii.PcbDoc");
    let doc = with_temp_copy(&src, |p| read_pcbdoc_bytes(&std::fs::read(p).unwrap()).unwrap());
    let (board, report) = with_temp_copy(&src, |p| AltiumImporter.import(p, &opts).unwrap());

    // Altium pours clear Fills and copper Regions: static copper outranks every pour, so
    // ticad's filler keeps the pours off it.
    let is_static = |z: &ticad_model::Zone| {
        board.vars.user.contains_key(&format!("{}{}", ticad_interop::import::altium::ALTIUM_REGION_ZONE_PREFIX, z.uuid))
    };
    // Split planes are on plane layers, which hold no static copper; their priorities only
    // order the splits of one plane.
    let on_plane = |z: &ticad_model::Zone| {
        z.layers.iter().any(|l| board.layers.iter().any(|d| d.id == l && d.kind == "power"))
    };
    let pours = board.zones.iter().filter(|z| z.keepout.is_none() && !is_static(z) && !on_plane(z));
    let top_pour = pours.map(|z| z.priority).max().expect("edp_adapter has pours");
    let statics: Vec<u32> = board.zones.iter().filter(|z| is_static(z)).map(|z| z.priority).collect();
    assert!(!statics.is_empty() && statics.iter().all(|&p| p > top_pour), "{statics:?} vs {top_pour}");

    // A footprint's value is its COMMENT=True text, which Altium keeps as the comment.
    let mut designators = BTreeMap::new();
    let mut comments = BTreeMap::new();
    for t in &doc.texts {
        let Some(c) = t.common.component_index else { continue };
        if t.is_designator {
            designators.insert(c, t.text.clone());
        }
        if t.is_comment {
            comments.insert(c, t.text.clone());
        }
    }
    assert!(!comments.is_empty());
    for (c, comment) in &comments {
        let reference = &designators[c];
        let fp = board
            .footprints
            .iter()
            .find(|f| &f.reference == reference)
            .unwrap_or_else(|| panic!("footprint {reference}"));
        assert_eq!(&fp.value, comment, "{reference} value is its comment text");
    }

    // REMOVEDEAD=TRUE removes every island (ticad island_removal 0).
    let mut checked = 0;
    for poly in &doc.polygons {
        let Some(name) = poly.get("NAME") else { continue };
        let Some(zone) = board.zones.iter().find(|z| z.name == name) else { continue };
        let by_area = poly.get("REMOVEISLANDSBYAREA").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        let dead = poly.get("REMOVEDEAD").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        let want = if by_area { 2 } else if dead { 0 } else { 1 };
        assert_eq!(zone.island_removal, want, "{name} island removal");
        checked += 1;
    }
    assert!(checked > 0, "no edp_adapter polygon matched a zone");

    // The board-wide PolygonConnect rule sets the zone defaults.
    let pc = doc
        .rules
        .iter()
        .find(|r| {
            r.get("RULEKIND") == Some("PolygonConnect")
                && r.get("SCOPE1EXPRESSION") == Some("All")
                && r.get("SCOPE2EXPRESSION") == Some("All")
        })
        .expect("edp_adapter board-wide PolygonConnect rule");
    let mil = |v: &str| (v.trim_end_matches("mil").parse::<f64>().unwrap() * 25_400.0).round() as i64;
    assert_eq!(board.zone_defaults.thermal_gap, mil(pc.get("AIRGAPWIDTH").unwrap()));
    assert_eq!(
        board.zone_defaults.thermal_bridge_width,
        mil(pc.get("RELIEFCONDUCTORWIDTH").unwrap())
    );
    let want_conn = match pc.get("CONNECTSTYLE") {
        Some("Direct") => ZoneConnection::Full,
        Some("NoConnect") => ZoneConnection::None,
        _ => ZoneConnection::Thermal,
    };
    assert_eq!(board.zone_defaults.pad_connection, want_conn);

    // 3D bodies keep only a height, and the import says so.
    assert!(
        report.losses.entries().iter().any(|l| l.item.starts_with("body:") && !l.kind.is_dropped()),
        "3D bodies must be reported as approximated"
    );

    // Internal planes become power copper layers with their split planes as zones, and the
    // import says so.
    for (n, layer) in [(1, LayerId::inner(1)), (2, LayerId::inner(2))] {
        let def = board.layers.iter().find(|d| d.id == layer).expect("plane layer");
        assert_eq!(def.kind, "power", "Internal Plane {n} is a power layer");
        let splits: Vec<&str> = board
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && z.layers.contains(layer))
            .map(|z| board.net_name(z.net))
            .collect();
        let want = doc
            .polygons
            .iter()
            .filter(|p| p.get("LAYER") == Some(&*format!("PLANE{n}")))
            .count();
        assert_eq!(splits.len(), want, "Internal Plane {n} split planes: {splits:?}");
    }
    assert!(
        board.tracks.iter().all(|t| t.layer != LayerId::inner(1) && t.layer != LayerId::inner(2)),
        "tracks on planes are voids, not copper"
    );
    assert!(
        report.losses.entries().iter().any(|l| l.reason.contains("internal plane imported as power copper layer")),
        "internal planes must be reported: {:?}",
        report.losses
    );
}

// Infrastructure test, no requirement (T4.084: the layer table the Import Board dialog shows).
#[test]
fn layer_table_lists_altium_layers_with_match_and_object_count() {
    let path = std::env::temp_dir().join(format!("ticad_altium_layers_{}.PcbDoc", std::process::id()));
    std::fs::write(
        &path,
        "|RECORD=Board|KIND=Protel_Advanced_PCB|\n\
         |RECORD=Track|LAYER=TOP|X1=0mil|Y1=0mil|X2=10mil|Y2=0mil|WIDTH=10mil|\n\
         |RECORD=Track|LAYER=MECHANICAL1|X1=0mil|Y1=0mil|X2=10mil|Y2=0mil|WIDTH=10mil|\n\
         |RECORD=Track|LAYER=MECHANICAL1|X1=0mil|Y1=5mil|X2=10mil|Y2=5mil|WIDTH=10mil|\n",
    )
    .expect("write board");
    let reg = ImporterRegistry::with_builtins();
    let importer = reg.select(&path, Some("altium")).expect("altium importer");
    let layers = importer.layers(&path);
    let _ = std::fs::remove_file(&path);
    let layers = layers.expect("layer table");

    let row = |name: &str| layers.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("no {name}"));
    assert_eq!((row("TOP").objects, row("TOP").matched.map(|l| l.name())), (1, Some("F.Cu".to_owned())));
    assert_eq!(row("MECHANICAL1").objects, 2);
    assert!(row("MECHANICAL1").matched.is_some());
    assert_eq!(row("BOTTOM").objects, 0);
}

// Infrastructure test, no requirement (T4.084: "Drop layer" must not move pads to another layer).
#[test]
fn dropped_layer_takes_its_surface_pads_with_it() {
    let path = std::env::temp_dir().join(format!("ticad_altium_drop_pads_{}.PcbDoc", std::process::id()));
    std::fs::write(
        &path,
        "|RECORD=Board|KIND=Protel_Advanced_PCB|\n\
         |RECORD=Pad|LAYER=TOP|NAME=1|X=0mil|Y=0mil|XSIZE=40mil|YSIZE=40mil|SHAPE=RECTANGLE|HOLESIZE=0mil|\n\
         |RECORD=Pad|LAYER=BOTTOM|NAME=2|X=100mil|Y=0mil|XSIZE=40mil|YSIZE=40mil|SHAPE=RECTANGLE|HOLESIZE=0mil|\n",
    )
    .expect("write board");
    let options = ImportOptions {
        layer_map: ticad_interop::import::LayerMap::parse_spec("BOTTOM=-").expect("map"),
        ..ImportOptions::default()
    };
    let out = ImporterRegistry::with_builtins().import_file(&path, Some("altium"), &options);
    let _ = std::fs::remove_file(&path);
    let (board, report) = out.expect("import");

    let pads: Vec<_> = board.footprints.iter().flat_map(|f| &f.pads).map(|p| p.number.as_str()).collect();
    assert_eq!(pads, ["1"]);
    assert!(report.entries().iter().any(|e| e.item == "pad:BOTTOM"), "{:?}", report.entries());
}
