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

/// Two rectangular courtyards, `L1` at (0,0)-(1,1) and `R1` at (`x`,0)-(`x`+1,1), drawn as
/// `fp_rect` with stroke `width` (mm) on F.CrtYd.
fn rect_board_text(width: f64, x: f64) -> String {
    rect_board_text_xy(width, x, 0.0)
}

/// As `rect_board_text`, with `R1` also raised by `y` mm.
fn rect_board_text_xy(width: f64, x: f64, y: f64) -> String {
    let rect = |at: f64, up: f64, uuid: &str| format!("(fp_rect (start {at} {up}) (end {} {}) (stroke (width {width}) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"{uuid}\"))", at + 1.0, up + 1.0);
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (31 \"F.CrtYd\" user)) (net 0 \"\")\n\
         (footprint \"Lib:L\" (layer \"F.Cu\") (at 0 0) (uuid \"f1\") (property \"Reference\" \"L1\") (property \"Value\" \"v\")\n{}\n)\n\
         (footprint \"Lib:R\" (layer \"F.Cu\") (at 0 0) (uuid \"f2\") (property \"Reference\" \"R1\") (property \"Value\" \"v\")\n{}\n)\n)\n",
        rect(0.0, 0.0, "r1"),
        rect(x, y, "r2")
    )
}

/// Overlap count of the placement score for the board text `text`.
fn count_for(name: &str, text: &str) -> usize {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-courtyard-rect-{}-{name}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, text).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let score = e.placement_score(5).unwrap();
    score.split("courtyard overlaps ").nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
}

// req: REQ_LIB_041
#[test]
fn req_lib_041_rect_courtyard_line_width_counts() {
    // A 0.05 mm courtyard line is drawn 0.025 mm either side of its centre line, so two
    // rectangles whose centre lines are 0.04 mm apart (the gap is less than one line width) have
    // touching outlines. The bounding-box test found these overlapping, and so must this one.
    assert_eq!(count_for("w05-gap004", &rect_board_text(0.05, 1.04)), 1);
    // 0.06 mm apart: the grown outlines are 0.01 mm clear, so no overlap (as the bounding boxes).
    assert_eq!(count_for("w05-gap006", &rect_board_text(0.05, 1.06)), 0);
    // The same geometry with zero line width: the centre lines alone leave a 0.04 mm gap.
    assert_eq!(count_for("w0-gap004", &rect_board_text(0.0, 1.04)), 0);
    // Diagonal neighbours meeting only at a corner: the grown boxes overlap by 0.01 mm at the
    // corner, which needs the corners kept sharp.
    assert_eq!(count_for("w05-diag004", &rect_board_text_xy(0.05, 1.04, 1.04)), 1);
    assert_eq!(count_for("w05-diag006", &rect_board_text_xy(0.05, 1.06, 1.06)), 0);
}

/// `OPEN1` has a single courtyard segment (open outline), `R1` a closed 1 mm square, and `NOCY`
/// has no courtyard at all. All three sit on F.Cu.
fn open_board_text() -> String {
    let seg = "(fp_line (start 0 0) (end 1 0) (stroke (width 0) (type solid)) (layer \"F.CrtYd\") (uuid \"o1\"))";
    let sq = |n: usize| format!("(fp_rect (start 0 0) (end 1 1) (stroke (width 0) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"q{n}\"))");
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (31 \"F.CrtYd\" user)) (net 0 \"\")\n\
         (footprint \"Lib:O\" (layer \"F.Cu\") (at 5 5) (uuid \"f1\") (property \"Reference\" \"OPEN1\") (property \"Value\" \"v\")\n{seg}\n)\n\
         (footprint \"Lib:R\" (layer \"F.Cu\") (at 5 5) (uuid \"f2\") (property \"Reference\" \"R1\") (property \"Value\" \"v\")\n{}\n)\n\
         (footprint \"Lib:N\" (layer \"F.Cu\") (at 9 9) (uuid \"f3\") (property \"Reference\" \"NOCY\") (property \"Value\" \"v\"))\n)\n",
        sq(1)
    )
}

// req: REQ_LIB_041
#[test]
fn req_lib_041_open_and_missing_courtyards_are_reported() {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-courtyard-open-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, open_board_text()).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();

    // Placing R1 on top of the open footprint names the open outline rather than skipping it.
    let placed = e.place("R1", Some(5.0), Some(5.0), None).unwrap();
    assert!(placed.contains("(courtyard open: OPEN1)"), "{placed}");

    // The score lists the open outline and the footprint that has no courtyard.
    let score = e.placement_score(5).unwrap();
    assert!(score.contains("| open courtyard: OPEN1"), "{score}");
    assert!(score.contains("| no courtyard: 1 (NOCY)"), "{score}");
}
