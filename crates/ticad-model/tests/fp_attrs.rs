use ticad_model::footprint::{Attrs, MountType};
use ticad_model::read::board_from_tree;

fn board(fp_body: &str) -> ticad_model::Board {
    let src = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\")\n(footprint \"Lib:X\" (layer \"F.Cu\") (at 1 2) (uuid \"u1\")\n{fp_body}\n(property \"Reference\" \"H1\") (property \"Value\" \"v\")))"
    );
    board_from_tree(&ticad_sexpr::parse(&src).unwrap(), None).unwrap()
}

// req: REQ_LIB_051
#[test]
fn req_lib_051_footprint_attributes_round_trip() {
    let words = ["smd", "board_only", "exclude_from_pos_files", "exclude_from_bom", "dnp", "allow_missing_courtyard", "allow_soldermask_bridges", "future_word"];
    let b = board(&format!("(attr {})", words.join(" ")));
    let a = &b.footprints[0].attrs;
    assert_eq!(a.mount, MountType::Smd);
    assert!(a.board_only && a.exclude_from_pos_files && a.exclude_from_bom && a.dnp);
    assert!(a.allow_missing_courtyard && a.allow_soldermask_bridges);
    // Unknown words are preserved and has_attr still answers for every word.
    assert_eq!(a.unknown, vec!["future_word".to_owned()]);
    assert!(b.footprints[0].has_attr("future_word") && b.footprints[0].has_attr("dnp") && !b.footprints[0].has_attr("through_hole"));
    let again = Attrs::from_words(a.to_words().iter().map(String::as_str));
    assert_eq!(&again, a);
    assert_eq!(Attrs::from_words(["through_hole"]).mount, MountType::ThroughHole);
    assert_eq!(board("").footprints[0].attrs.mount, MountType::Other);
}

// req: REQ_LIB_052
#[test]
fn req_lib_052_description_keywords_datasheet() {
    let b = board("(descr \"Mounting hole 3.2 mm\") (tags \"mount hole M3\") (property \"Datasheet\" \"https://example.com/ds.pdf\")");
    let f = &b.footprints[0];
    assert_eq!(f.description, "Mounting hole 3.2 mm");
    assert_eq!(f.keywords, "mount hole M3");
    assert_eq!(f.datasheet, "https://example.com/ds.pdf");
    let b = board("(property \"Description\" \"from property\")");
    assert_eq!(b.footprints[0].description, "from property");
    assert_eq!(b.footprints[0].datasheet, "");
}

// req: REQ_LIB_061
#[test]
fn req_lib_061_board_only_footprint_survives_netlist_import() {
    let b = board("(attr board_only exclude_from_bom)");
    assert!(b.footprints[0].is_board_only());
    assert!(!board("(attr smd)").footprints[0].is_board_only());
}
