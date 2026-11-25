//! T1.117: KiCad 9 jumper pad groups are read from the footprint node: `jumper_pad_groups` lists
//! the groups, and `duplicate_pad_numbers_are_jumpers yes` adds one group per repeated number.

use ticad_model::read::board_from_tree;

fn board(footprint_body: &str) -> ticad_model::Board {
    let src = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\")\n\
         (footprint \"Lib:X\" (layer \"F.Cu\") (at 1 2) (uuid \"u1\") (property \"Reference\" \"J1\") (property \"Value\" \"v\")\n{footprint_body}))"
    );
    board_from_tree(&ticad_sexpr::parse(&src).unwrap(), None).unwrap()
}

const PAD_1: &str = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"a1\"))";
const PAD_2: &str = "(pad \"2\" smd rect (at 2 0) (size 1 1) (layers \"F.Cu\") (uuid \"a2\"))";

// req: REQ_LIB_024
#[test]
fn req_lib_024_jumper_pad_groups_are_read_from_kicad_token() {
    let b = board(&format!("(duplicate_pad_numbers_are_jumpers no) (jumper_pad_groups (\"1\" \"2\") (\"3\" \"4\"))\n{PAD_1}{PAD_2}"));
    assert_eq!(b.footprints[0].jumper_groups, vec![vec!["1".to_owned(), "2".to_owned()], vec!["3".to_owned(), "4".to_owned()]]);
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_duplicate_pad_numbers_form_implicit_groups_only_when_flag_is_yes() {
    let pads = "(pad \"5\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"b1\"))\n(pad \"5\" smd rect (at 2 0) (size 1 1) (layers \"F.Cu\") (uuid \"b2\"))\n(pad \"6\" smd rect (at 4 0) (size 1 1) (layers \"F.Cu\") (uuid \"b3\"))";
    let yes = board(&format!("(duplicate_pad_numbers_are_jumpers yes)\n{pads}"));
    assert_eq!(yes.footprints[0].jumper_groups, vec![vec!["5".to_owned()]]);
    let no = board(&format!("(duplicate_pad_numbers_are_jumpers no)\n{pads}"));
    assert!(no.footprints[0].jumper_groups.is_empty());
}
