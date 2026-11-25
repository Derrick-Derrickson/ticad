//! T1.117: jumper pad groups are stored on the footprint node as an extension property and read
//! back equal; the property is removed when there are no groups.

use ticad_model::footprint::{self, Footprint};
use ticad_model::read::board_from_tree;

fn footprint_with(groups: Vec<Vec<String>>) -> Footprint {
    let src = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\")\n\
               (footprint \"Lib:X\" (layer \"F.Cu\") (at 1 2) (uuid \"u1\") (property \"Reference\" \"J1\") (property \"Value\" \"v\")))";
    let b = board_from_tree(&ticad_sexpr::parse(src).unwrap(), None).unwrap();
    let mut f = b.footprints[0].clone();
    f.jumper_groups = groups;
    f
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_jumper_groups_round_trip_on_footprint_node() {
    let groups = vec![vec!["1".to_owned(), "2".to_owned()], vec!["3".to_owned(), "4".to_owned(), "5".to_owned()]];
    let mut node = ticad_sexpr::parse("(footprint \"Lib:X\")").unwrap();
    footprint::write_jumper(&mut node, &footprint_with(groups.clone())).unwrap();
    let mut back = footprint_with(Vec::new());
    footprint::read_jumper(&node, &mut back);
    assert_eq!(back.jumper_groups, groups);

    // No groups: the property is removed again and reads back empty.
    footprint::write_jumper(&mut node, &footprint_with(Vec::new())).unwrap();
    footprint::read_jumper(&node, &mut back);
    assert!(back.jumper_groups.is_empty());
}
