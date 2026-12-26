//! Bulk remapping of 3D model paths (T4.034): the rewrite rules. The tests of the
//! `model.remap_paths` command are in `ticad-edit`.

use ticad_lib::model_paths::Rule;

#[test]
fn rules_match_the_written_text_and_report_errors() {
    let apply = |r: &str, p: &str| Rule::parse(r).unwrap().apply(p);
    assert_eq!(apply("library:/a/lib=/b", "/a/library/x.step"), None, "whole components only");
    assert_eq!(apply("library:C:\\old=${NEW}", "C:\\old\\x.step").as_deref(), Some("${NEW}/x.step"));
    assert_eq!(apply("var:A=B", "$(A)/x/${AB}/y").as_deref(), Some("${B}/x/${AB}/y"));
    assert_eq!(apply("pattern:\\.wrl$=.step", "${A}/x.wrl").as_deref(), Some("${A}/x.step"));
    assert_eq!(apply("pattern:^\\$\\{KICAD([0-9]+)_3DMODEL_DIR\\}=${V$1}", "${KICAD8_3DMODEL_DIR}/x").as_deref(), Some("${V8}/x"));
    assert_eq!(apply("prefix:/a=/a", "/a/x"), None, "no change is not a change");
    for bad in ["", "prefix", "prefix:=x", "bogus:a=b", "pattern:(=x", "var:${A=x"] {
        assert!(Rule::parse(bad).is_err(), "{bad}");
    }
}
