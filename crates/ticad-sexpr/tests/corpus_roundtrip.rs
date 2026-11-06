//! Every corpus board must round-trip byte-identically through parse -> KiCad-style write.
use std::path::Path;

#[test]
fn corpus_boards_round_trip_byte_identical() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut n = 0;
    let mut failures = Vec::new();
    for dir in std::fs::read_dir(&root).expect("corpus/boards") {
        for f in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) != Some("kicad_pcb") {
                continue;
            }
            n += 1;
            let src = std::fs::read_to_string(&p).unwrap();
            let tree = ticad_sexpr::parse(&src).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            let out = ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal);
            // Expected = what KiCad's own formatter makes of the source text (a few demo files were
            // written by older KiCad versions and are not in canonical form).
            let expected = ticad_sexpr::prettify(&src, ticad_sexpr::FormatMode::Normal);
            assert_eq!(ticad_sexpr::parse(&out).unwrap(), tree, "{}: tree changed", p.display());
            if out != expected {
                let line = expected.lines().zip(out.lines()).position(|(a, b)| a != b).unwrap_or(0);
                failures.push(format!("{} (first diff at line {})", p.display(), line + 1));
            }
        }
    }
    assert!(n > 0, "no corpus boards found");
    assert!(failures.is_empty(), "round-trip mismatches:\n{}", failures.join("\n"));
}
