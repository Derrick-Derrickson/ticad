//! T1.088: the placement overlap query uses the courtyard outline, not its bounding rectangle.

use std::path::PathBuf;
use ticad_engine::Engine;

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two footprints on F.Cu: `L1` has an L-shaped courtyard (0,0)-(4,0)-(4,1)-(1,1)-(1,4)-(0,4),
/// whose bounding box is 4 x 4 mm but whose notch is the square (1..4, 1..4). `R1` is a 1 mm
/// square courtyard placed at `r1_at`.
fn board_text(r1_at: (f64, f64)) -> String {
    let seg = |a: (f64, f64), b: (f64, f64), n: usize| {
        format!("(fp_line (start {} {}) (end {} {}) (stroke (width 0) (type solid)) (layer \"F.CrtYd\") (uuid \"s{n}\"))", a.0, a.1, b.0, b.1)
    };
    let l = [(0.0, 0.0), (4.0, 0.0), (4.0, 1.0), (1.0, 1.0), (1.0, 4.0), (0.0, 4.0)];
    let l_lines: Vec<String> = (0..l.len()).map(|i| seg(l[i], l[(i + 1) % l.len()], i)).collect();
    let (x, y) = r1_at;
    let r_lines: Vec<String> = [((0.0, 0.0), (1.0, 0.0)), ((1.0, 0.0), (1.0, 1.0)), ((1.0, 1.0), (0.0, 1.0)), ((0.0, 1.0), (0.0, 0.0))]
        .iter()
        .enumerate()
        .map(|(i, (a, b))| seg((a.0 + x, a.1 + y), (b.0 + x, b.1 + y), 10 + i))
        .collect();
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (31 \"F.CrtYd\" user)) (net 0 \"\")\n\
         (footprint \"Lib:L\" (layer \"F.Cu\") (at 0 0) (uuid \"f1\") (property \"Reference\" \"L1\") (property \"Value\" \"v\")\n{}\n)\n\
         (footprint \"Lib:R\" (layer \"F.Cu\") (at 0 0) (uuid \"f2\") (property \"Reference\" \"R1\") (property \"Value\" \"v\")\n{}\n)\n)\n",
        l_lines.join("\n"),
        r_lines.join("\n")
    )
}

/// The courtyard overlap count of the placement score for a board with `R1` at `r1_at`.
fn overlap_count(name: &str, r1_at: (f64, f64)) -> usize {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-courtyard-engine-{}-{name}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, board_text(r1_at)).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let score = e.placement_score(5).unwrap();
    score.split("courtyard overlaps ").nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
}

// req: REQ_LIB_041
#[test]
fn req_lib_041_courtyard_overlap_uses_outline() {
    // R1 sits in the L's notch: inside the bounding box, outside the outline, so no overlap.
    assert_eq!(overlap_count("notch", (2.5, 2.5)), 0);
    // R1 sits on the L's arm: a real overlap.
    assert_eq!(overlap_count("arm", (0.5, 2.5)), 1);
}
