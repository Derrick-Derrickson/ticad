//! An Altium board exported by ticad goes back into its Altium project: Altium's "Update PCB
//! Document" must match it to the schematic with no spurious component, net, class or
//! differential pair changes, and the components keep their 3D bodies, moved with them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_interop::export::altium::writer::write_pcbdoc_ascii;
use ticad_interop::export::ExportOptions;
use ticad_interop::import::altium::identity::{decode_props, Pose, ALTIUM_POSE_FIELD};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumBoardDoc, AltiumImporter};
use ticad_interop::import::{ImportOptions, Importer};
use ticad_model::{Board, LayerId, Nm, Point};

fn corpus(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium").join(rel)
}

struct TempFile(PathBuf);

impl TempFile {
    fn copy_of(src: &Path, name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_altium_eco_{}_{name}", std::process::id()));
        std::fs::copy(src, &p).expect("copy corpus file to temp");
        Self(p)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn import(rel: &str, name: &str) -> (Board, AltiumBoardDoc) {
    let tmp = TempFile::copy_of(&corpus(rel), name);
    let doc = read_pcbdoc_bytes(&std::fs::read(&tmp.0).unwrap()).expect("read source");
    let (board, _) = AltiumImporter.import(&tmp.0, &ImportOptions::default()).expect("import");
    (board, doc)
}

/// Save as a ticad board file and read it back, as a user's edit session would.
fn save_and_reopen(board: &Board) -> Board {
    let empty_tree = ticad_sexpr::Sexpr::list(vec![ticad_sexpr::Sexpr::atom("kicad_pcb")]);
    let tree = ticad_core::save::update_tree(&empty_tree, &Board::new(), board);
    let text = ticad_sexpr::to_compact(&tree);
    let parsed = ticad_sexpr::parse(&text).expect("parse saved board");
    ticad_model::read::from_sexpr(&parsed).expect("reload saved board")
}

fn export(board: &Board) -> (AltiumBoardDoc, ticad_interop::export::ExportReport) {
    let (bytes, report) = write_pcbdoc_ascii(board, &ExportOptions::default()).expect("export");
    (read_pcbdoc_bytes(&bytes).expect("read export back"), report)
}

/// Keys of a record but the record's own numbering.
fn keys(props: &[(String, String)], skip: &[&str]) -> Vec<(String, String)> {
    props
        .iter()
        .filter(|(k, _)| !skip.iter().any(|s| k.eq_ignore_ascii_case(s)))
        .cloned()
        .collect()
}

fn by_name(recs: &[ticad_interop::import::altium::AltiumPropertyRecord]) -> BTreeMap<String, Vec<(String, String)>> {
    recs.iter()
        .map(|r| (r.get("NAME").unwrap_or("").to_owned(), keys(&r.properties, &["ID", "INDEXFORSAVE"])))
        .collect()
}

#[test]
fn ascii_round_trip_keeps_component_net_pair_and_class_identities() {
    let (board, src) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "ident.PcbDoc");
    let board = save_and_reopen(&board);
    let (out, _) = export(&board);

    // Components: the schematic link and the other keys Altium matches or shows.
    assert_eq!(out.components.len(), src.components.len());
    let ident = |c: &ticad_interop::import::altium::AltiumPropertyRecord| {
        c.get("SOURCEUNIQUEID").unwrap_or("").to_owned()
    };
    let theirs: BTreeMap<String, &_> = src.components.iter().map(|c| (ident(c), c)).collect();
    for c in &out.components {
        let s = theirs.get(&ident(c)).expect("component with the source's SOURCEUNIQUEID");
        for k in [
            "UNIQUEID", "SOURCEDESIGNATOR", "SOURCEHIERARCHICALPATH", "SOURCEFOOTPRINTLIBRARY",
            "SOURCELIBREFERENCE", "SOURCECOMPONENTLIBRARY", "CHANNELOFFSET", "FOOTPRINTDESCRIPTION",
            "COMMENTAUTOPOSITION", "UNIONINDEX", "JUMPERSVISIBLE", "PATTERN",
        ] {
            assert_eq!(c.get(k), s.get(k), "{}: {k}", ident(c));
        }
        let dup = c.properties.iter().filter(|(k, _)| k == "SOURCEDESIGNATOR").count();
        assert_eq!(dup, 1, "one SOURCEDESIGNATOR per component");
    }

    // Nets keep every key (UNIQUEID, colour, routing widths).
    assert_eq!(by_name(&out.nets), by_name(&src.nets));

    // Differential pairs: the same pairs with their own keys.
    assert_eq!(src.differential_pairs.len(), 19);
    assert_eq!(by_name(&out.differential_pairs), by_name(&src.differential_pairs));

    // Classes ticad writes keep their UNIQUEID and auto-generated kind.
    let classes = |d: &AltiumBoardDoc| -> BTreeMap<String, (Option<String>, Option<String>)> {
        d.classes
            .iter()
            .filter(|c| c.get("SUPERCLASS") != Some("TRUE"))
            .map(|c| {
                (
                    format!("{}.{}", c.get("KIND").unwrap_or(""), c.get("NAME").unwrap_or("")),
                    (c.get("UNIQUEID").map(str::to_owned), c.get("AUTOGENERATEDCLASSKIND").map(str::to_owned)),
                )
            })
            .collect()
    };
    let (ours, theirs) = (classes(&out), classes(&src));
    assert!(ours.len() >= 4, "classes written: {ours:?}");
    for (k, v) in &ours {
        assert_eq!(Some(v), theirs.get(k), "class {k}");
    }
}

#[test]
fn bodies_of_unmoved_components_are_written_verbatim() {
    let (board, src) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "bodies.PcbDoc");
    let board = save_and_reopen(&board);
    let (out, report) = export(&board);
    assert_eq!(src.component_bodies.len(), 99);
    assert_eq!(out.component_bodies.len(), 99);
    let skip = ["COMPONENT", "INDEXFORSAVE", "RECORD"];
    let src_bodies: Vec<_> = src.component_bodies.iter().map(|b| keys(&b.properties, &skip)).collect();
    for b in &out.component_bodies {
        assert!(
            src_bodies.contains(&keys(&b.properties, &skip)),
            "body not written verbatim: {:?}",
            b.properties.iter().take(6).collect::<Vec<_>>()
        );
    }
    // The owner of each body is still the same component.
    let owner = |d: &AltiumBoardDoc, b: &ticad_interop::import::altium::AltiumComponentBody| {
        let ci = b.common.component_index.unwrap() as usize;
        d.components[ci].get("SOURCEUNIQUEID").unwrap_or("").to_owned()
    };
    let mut a: Vec<_> = src.component_bodies.iter().map(|b| owner(&src, b)).collect();
    let mut o: Vec<_> = out.component_bodies.iter().map(|b| owner(&out, b)).collect();
    a.sort();
    o.sort();
    assert_eq!(a, o);
    // The two embedded STEP models cannot travel in ASCII: said so in the report.
    assert!(
        report.losses.iter().any(|l| l.item.starts_with("body:") && l.reason.contains("STEP")),
        "embedded models reported"
    );
}

#[test]
fn binary_bodies_are_written_with_their_outlines() {
    let (board, src) = import("edp_adapter/edp_adapter.PcbDoc", "bin.PcbDoc");
    let (out, _) = export(&board);
    assert_eq!(src.component_bodies.len(), 99);
    assert_eq!(out.component_bodies.len(), 99);
    let outlines = |d: &AltiumBoardDoc| {
        let mut v: Vec<Vec<(i64, i64)>> = d
            .component_bodies
            .iter()
            .map(|b| b.outline.iter().map(|p| (p.x_nm / 10, p.y_nm / 10)).collect())
            .collect();
        v.sort();
        v
    };
    assert_eq!(outlines(&out), outlines(&src));
    for b in &out.component_bodies {
        assert_eq!(b.common.layer, "MECHANICAL13");
        assert!(b.properties.iter().all(|(k, _)| k != "V7_LAYER" && !k.starts_with("RAW_")));
    }
    // 3D bodies keep their heights and the two STEP bodies their model reference.
    let steps = out
        .component_bodies
        .iter()
        .filter(|b| b.properties.iter().any(|(k, v)| k == "MODEL.EMBED" && v == "TRUE"))
        .count();
    assert_eq!(steps, 2);
    // As Altium saves them: shape-based, and an embedded model named as in the Models stream.
    for b in &out.component_bodies {
        let get = |key: &str| b.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("ISSHAPEBASED"), Some("TRUE"));
        if get("MODEL.EMBED") == Some("TRUE") {
            assert!(get("MODEL.NAME").is_some_and(|n| !n.is_empty()), "embedded model has a name");
        }
    }
    // A body whose model is in neither Models stream gets no made-up empty name.
    for b in &src.component_bodies {
        assert!(b.properties.iter().all(|(k, v)| k != "MODEL.NAME" || !v.is_empty()), "empty MODEL.NAME");
    }
}

/// A body vertex in its footprint's own frame (Altium coordinates in, ticad frame out).
fn local(v: (Nm, Nm), pose: &Pose) -> Point {
    let p = Point::new(v.0, -v.1);
    let rel = Point::new(p.x - pose.pos.x, p.y - pose.pos.y).rotated(-pose.angle);
    if pose.back { Point::new(rel.x, -rel.y) } else { rel }
}

fn pose_of(fp: &ticad_model::footprint::Footprint) -> Pose {
    Pose { pos: fp.pos, angle: fp.angle, back: fp.layer == LayerId::B_CU }
}

#[test]
fn bodies_move_rotate_and_flip_with_their_footprint() {
    let (mut board, _) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "move.PcbDoc");
    // Pick an extruded body's component and a STEP one.
    let body_of = |b: &Board, r: &str| -> Vec<String> {
        b.footprints
            .iter()
            .find(|f| f.reference == r)
            .unwrap()
            .fields
            .iter()
            .filter(|f| f.name.starts_with("altium:body."))
            .map(|f| f.text.clone())
            .collect()
    };
    for r in ["C10C", "P10C"] {
        assert!(!body_of(&board, r).is_empty(), "{r} has a body");
    }
    let before: BTreeMap<String, Vec<Point>> = ["C10C", "P10C"]
        .iter()
        .map(|r| {
            let fp = board.footprints.iter().find(|f| f.reference == *r).unwrap();
            let pose = pose_of(fp);
            let pts = body_of(&board, r)
                .iter()
                .flat_map(|t| vertices(&decode_props(t)))
                .map(|v| local(v, &pose))
                .collect();
            (r.to_string(), pts)
        })
        .collect();
    let projection = |props: &[(String, String)]| {
        props.iter().find(|(k, _)| k == "BODYPROJECTION").map(|(_, v)| v.clone())
    };
    let c10c_proj = projection(&decode_props(&body_of(&board, "C10C")[0]));
    let p10c_then = pose_of(board.footprints.iter().find(|f| f.reference == "P10C").unwrap());
    let rotz_then = decode_props(&body_of(&board, "P10C")[0])
        .iter()
        .find(|(k, _)| k == "MODEL.3D.ROTZ")
        .unwrap()
        .1
        .parse::<f64>()
        .unwrap();

    // Move and turn C10C by 30°, flip P10C and turn it.
    let pairs = board.layer_pairs.clone();
    for fp in board.footprints.iter_mut() {
        if fp.reference == "C10C" {
            let to = Point::new(fp.pos.x + 2_540_000, fp.pos.y - 1_270_000);
            place_footprint_in_place(fp, to, fp.angle + 30.0);
        } else if fp.reference == "P10C" {
            flip_footprint_in_place(fp, FlipAxis::LeftRight, &pairs);
            let (pos, a) = (fp.pos, fp.angle + 90.0);
            place_footprint_in_place(fp, pos, a);
        }
    }
    let (out, report) = export(&board);
    let (reimported, _) = {
        let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
        let p = std::env::temp_dir().join(format!("ticad_altium_eco_{}_moved.PcbDoc", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let r = AltiumImporter.import(&p, &ImportOptions::default()).unwrap();
        let _ = std::fs::remove_file(&p);
        r
    };
    assert_eq!(out.component_bodies.len(), 99);
    for r in ["C10C", "P10C"] {
        let fp = reimported.footprints.iter().find(|f| f.reference == r).unwrap();
        let pose = Pose::decode(&fp.field(ALTIUM_POSE_FIELD).unwrap().text).unwrap();
        let now: Vec<Point> = body_of(&reimported, r)
            .iter()
            .flat_map(|t| vertices(&decode_props(t)))
            .map(|v| local(v, &pose))
            .collect();
        let was = &before[r];
        assert!(was.len() >= 3, "{r} has an outline");
        assert_eq!(now.len(), was.len(), "{r} vertex count");
        for (a, b) in now.iter().zip(was) {
            assert!(
                (a.x - b.x).abs() <= 10 && (a.y - b.y).abs() <= 10,
                "{r}: body vertex moved in the footprint frame: {a:?} vs {b:?}"
            );
        }
    }
    // The flipped body now projects onto the other side; the moved one does not.
    let p10c = decode_props(&body_of(&reimported, "P10C")[0]);
    assert_eq!(projection(&p10c).as_deref(), Some("1"));
    assert_eq!(projection(&decode_props(&body_of(&reimported, "C10C")[0])), c10c_proj);
    // The STEP model turns with the component.
    let rotz = p10c.iter().find(|(k, _)| k == "MODEL.3D.ROTZ").unwrap().1.parse::<f64>().unwrap();
    let fp = reimported.footprints.iter().find(|f| f.reference == "P10C").unwrap();
    let want = p10c_then.map_angle(rotz_then, &pose_of(fp));
    let d = (rotz - want).rem_euclid(360.0);
    assert!(d < 0.01 || d > 359.99, "STEP model angle {rotz}, expected {want}");
    assert!(
        report.losses.iter().any(|l| l.item == "body:P10C" && l.reason.contains("flipped")),
        "a flipped STEP body is reported"
    );
}

fn vertices(props: &[(String, String)]) -> Vec<(Nm, Nm)> {
    let get = |k: &str| props.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone());
    let n: usize = get("MAINCONTOURVERTEXCOUNT").and_then(|v| v.parse().ok()).unwrap_or(0);
    (0..n)
        .map(|i| {
            let c = |k: String| {
                ticad_interop::import::altium::records::parse_ascii_coord_to_nm(&get(&k).unwrap()).unwrap()
            };
            (c(format!("VX{i}")), c(format!("VY{i}")))
        })
        .collect()
}

#[test]
fn a_copied_component_does_not_share_its_originals_link() {
    let (mut board, _) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "dup.PcbDoc");
    let mut copy = board.footprints.iter().find(|f| f.reference == "C10C").unwrap().clone();
    copy.reference = "C999".to_owned();
    copy.uuid = format!("{}-copy", copy.uuid);
    board.footprints.push(copy);
    let (out, report) = export(&board);
    let links = out
        .components
        .iter()
        .filter(|c| c.get("SOURCEUNIQUEID") == Some("\\IMJRJHOQ"))
        .count();
    assert_eq!(links, 1, "only the original keeps the schematic link");
    assert!(report.losses.iter().any(|l| l.item == "component:C999"));
}

fn set_field(fp: &mut ticad_model::footprint::Footprint, name: &str, text: &str) {
    match fp.fields.iter_mut().find(|f| f.name == name) {
        Some(f) => f.text = text.to_owned(),
        None => panic!("{} has no field {name}", fp.reference),
    }
}

fn remove_field(fp: &mut ticad_model::footprint::Footprint, name: &str) {
    fp.fields.retain(|f| f.name != name);
}

#[test]
fn channels_sharing_a_schematic_part_all_keep_their_links() {
    // A multi-channel design: one schematic part, placed once per channel. The channels share
    // SOURCEUNIQUEID and differ in SOURCEHIERARCHICALPATH (and have their own UNIQUEIDs).
    let (mut board, _) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "mc.PcbDoc");
    let mut ch2 = board.footprints.iter().find(|f| f.reference == "C10C").unwrap().clone();
    ch2.reference = "C10C_CH2".to_owned();
    ch2.uuid = format!("{}-ch2", ch2.uuid);
    set_field(&mut ch2, "altium:SOURCEHIERARCHICALPATH", "it6251_core_CH2");
    set_field(&mut ch2, "altium:UNIQUEID", "CHANNEL2");
    board.footprints.push(ch2);
    // Without UNIQUEIDs the sheet path alone tells the channels apart.
    let mut ch3 = board.footprints.iter().find(|f| f.reference == "C10C").unwrap().clone();
    ch3.reference = "C10C_CH3".to_owned();
    ch3.uuid = format!("{}-ch3", ch3.uuid);
    set_field(&mut ch3, "altium:SOURCEHIERARCHICALPATH", "it6251_core_CH3");
    remove_field(&mut ch3, "altium:UNIQUEID");
    board.footprints.push(ch3);
    let (out, report) = export(&board);
    let linked = out
        .components
        .iter()
        .filter(|c| c.get("SOURCEUNIQUEID") == Some("\\IMJRJHOQ"))
        .count();
    assert_eq!(linked, 3, "every channel keeps its link");
    assert!(!report.losses.iter().any(|l| l.item.starts_with("component:C10C")), "{:?}", report.losses);
}

#[test]
fn the_original_keeps_its_link_wherever_the_copy_sorts() {
    let (mut board, _) = import("edp_adapter/edp_adapter.altium-ascii.PcbDoc", "first.PcbDoc");
    let mut copy = board.footprints.iter().find(|f| f.reference == "C10C").unwrap().clone();
    copy.reference = "C999".to_owned();
    copy.uuid = format!("{}-copy", copy.uuid);
    // The copy comes first in the board's order.
    let rest: Vec<_> = board.footprints.iter().cloned().collect();
    board.footprints.clear();
    board.footprints.push(copy);
    for fp in rest {
        board.footprints.push(fp);
    }
    assert_eq!(board.footprints.nth(0).unwrap().reference, "C999");
    let (out, report) = export(&board);
    let linked = out
        .components
        .iter()
        .filter(|c| c.get("SOURCEUNIQUEID") == Some("\\IMJRJHOQ"))
        .count();
    assert_eq!(linked, 1);
    // The footprint still named by its Altium designator keeps the link; the copy loses it.
    assert!(report.losses.iter().any(|l| l.item == "component:C999"));
    assert!(!report.losses.iter().any(|l| l.item == "component:C10C"));
}

#[test]
fn body_holes_move_with_their_footprint() {
    use ticad_interop::import::altium::identity::move_body_record;
    let body = "LAYER=MECHANICAL13|MAINCONTOURVERTEXCOUNT=4|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=100mil|VY1=0mil|\
KIND2=0|VX2=100mil|VY2=100mil|KIND3=0|VX3=0mil|VY3=100mil|HOLECOUNT=1|HOLE0VERTEXCOUNT=3|\
H0VX0=40mil|H0VY0=40mil|H0VX1=60mil|H0VY1=40mil|H0VX2=50mil|H0VY2=60mil|TEXTURE=|TEXTURECENTERX=0mil|TEXTURECENTERY=0mil";
    let from = Pose { pos: Point::new(0, 0), angle: 0.0, back: false };
    // Moved 1000 mil right in Altium (ticad x grows the same way).
    let to = Pose { pos: Point::new(25_400_000, 0), angle: 0.0, back: false };
    let (moved, _) = move_body_record(body, &from, &to, (0, 0));
    let props: BTreeMap<String, String> = decode_props(&moved).into_iter().collect();
    let mil = |k: &str| props[k].trim_end_matches("mil").parse::<f64>().unwrap();
    assert!((mil("VX1") - 1100.0).abs() < 1e-3);
    assert!((mil("H0VX0") - 1040.0).abs() < 1e-3, "{}", props["H0VX0"]);
    assert!((mil("H0VY2") - 60.0).abs() < 1e-3);
    // An unused texture centre stays at 0,0.
    assert!(mil("TEXTURECENTERX").abs() < 1e-9);
}

/// Saving the imported board with its project files and opening it again changes nothing
/// Altium counts: the reopened "Default" net class (KiCad's home for the board defaults, which
/// the project file always holds) adds no rules, and an empty footprint text is kept.
#[test]
fn a_saved_and_reopened_board_exports_the_same_rules_and_texts() {
    let (board, _) = import("edp_adapter/edp_adapter.PcbDoc", "reopen.PcbDoc");
    let (direct, _) = export(&board);
    let dir = std::env::temp_dir().join(format!("ticad_altium_eco_{}_reopen", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("reopen.kicad_pcb");
    ticad_core::session::Session::from_board(board).save(Some(&path)).expect("save");
    let reopened = ticad_core::session::Session::open(&path).expect("open saved board").board;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(reopened.rules.netclasses().iter().any(|c| c.name == "Default" && c.clearance.is_some()));
    let (out, _) = export(&reopened);

    let rule_names = |d: &AltiumBoardDoc| {
        let mut v: Vec<String> = d.rules.iter().filter_map(|r| r.get("NAME").map(str::to_owned)).collect();
        v.sort();
        v
    };
    assert_eq!(rule_names(&out), rule_names(&direct));
    let texts = |d: &AltiumBoardDoc| {
        let mut v: Vec<String> = d.texts.iter().map(|t| t.text.clone()).collect();
        v.sort();
        v
    };
    assert_eq!(texts(&out), texts(&direct));
    assert!(direct.texts.iter().any(|t| t.text.is_empty()), "the source's empty text is exported");
}

/// A body read from a binary file keeps its common flags in ASCII: 0x04 clear is locked.
#[test]
fn binary_body_flags_are_written_as_altium_keys() {
    use ticad_interop::import::altium::identity::body_record;
    use ticad_interop::import::altium::records::{AltiumComponentBody, PrimitiveCommon, RegionVertex};
    let body = |flags: u16| AltiumComponentBody {
        common: PrimitiveCommon { layer: "MECHANICAL13".to_owned(), flags, ..Default::default() },
        name: String::new(),
        standoff_height_nm: 0,
        overall_height_nm: 0,
        outline: vec![RegionVertex { x_nm: 0, y_nm: 0 }, RegionVertex { x_nm: 254_000, y_nm: 0 }],
        properties: vec![
            ("MODELID".to_owned(), "{X}".to_owned()),
            ("RAW_BINARY_RECORD".to_owned(), "00".to_owned()),
        ],
    };
    let get = |flags: u16, key: &str| {
        decode_props(&body_record(&body(flags))).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
    };
    // Locked, selected, a polygon outline, not user-routed.
    for (key, v) in [("LOCKED", "TRUE"), ("SELECTION", "TRUE"), ("POLYGONOUTLINE", "TRUE"), ("USERROUTED", "FALSE")] {
        assert_eq!(get(0x0003, key).as_deref(), Some(v), "{key}");
    }
    // Unlocked and user-routed, nothing else.
    for (key, v) in [("LOCKED", "FALSE"), ("SELECTION", "FALSE"), ("POLYGONOUTLINE", "FALSE"), ("USERROUTED", "TRUE")] {
        assert_eq!(get(0x000C, key).as_deref(), Some(v), "{key}");
    }
}
