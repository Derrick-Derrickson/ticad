//! T3.098: comparison of placed footprints with their library sources (`ticad_lib::compare`,
//! `lib.compare` and the library mismatch check built on it).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_drc::DrcMode;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_lib::compare::{compare, Change, Difference, Tolerance};
use ticad_model::footprint::Footprint;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The library footprint every fixture starts from.
fn library_source(name: &str) -> String {
    format!(
        r#"(footprint "{name}"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -4 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "{name}" (at 0 4 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (attr smd)
  (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
  (fp_rect (start -3 -3) (end 3 3) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
  (fp_arc (start -1 1) (mid 0 2) (end 1 1) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
  (fp_circle (center 0 2.5) (end 0.5 2.5) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
  (fp_poly (pts (xy 2 1) (xy 2.5 1) (xy 2.5 1.5)) (stroke (width 0.1) (type solid)) (fill yes) (layer "F.Fab"))
  (fp_text user "PIN1" (at -2 0 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (pad "1" smd roundrect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25))
  (pad "2" thru_hole circle (at 0.8 0.5) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask"))
)
"#
    )
}

/// The same footprint as placed on a board: at `at`, rotated `angle`, on the back when `back`.
/// The file holds local coordinates (mirrored in y on the back) and absolute angles.
fn placed_source(lib_id: &str, n: usize, at: (f64, f64), angle: f64, back: bool) -> String {
    let y = |v: f64| if back { -v } else { v };
    let l = if back { "B" } else { "F" };
    let justify = if back { " (justify mirror)" } else { "" };
    let font = format!("(effects (font (size 1 1) (thickness 0.15)){justify})");
    let id = |k: usize| format!("(uuid \"00000000-0000-0000-{k:04}-{n:012}\")");
    let (x0, y0) = at;
    let (u0, u1, u2, u3, u4) = (id(0), id(1), id(2), id(3), id(4));
    let (u5, u6, u7, u8_, u9, u10) = (id(5), id(6), id(7), id(8), id(9), id(10));
    format!(
        r#"(footprint "{lib_id}"
  (layer "{l}.Cu")
  {u0}
  (at {x0} {y0} {angle})
  (property "Reference" "R{n}" (at 0 {ry} {angle}) (layer "{l}.SilkS") {u1} {font})
  (property "Value" "4k7" (at 0 {vy} {angle}) (layer "{l}.Fab") {u2} {font})
  (attr smd)
  (fp_line (start -1.5 {m07}) (end 1.5 {m07}) (stroke (width 0.12) (type solid)) (layer "{l}.SilkS") {u3})
  (fp_rect (start -3 {m3}) (end 3 {p3}) (stroke (width 0.05) (type solid)) (fill no) (layer "{l}.CrtYd") {u4})
  (fp_arc (start -1 {p1}) (mid 0 {p2}) (end 1 {p1}) (stroke (width 0.12) (type solid)) (layer "{l}.SilkS") {u5})
  (fp_circle (center 0 {p25}) (end 0.5 {p25}) (stroke (width 0.1) (type solid)) (fill no) (layer "{l}.Fab") {u6})
  (fp_poly (pts (xy 2 {p1}) (xy 2.5 {p1}) (xy 2.5 {p15})) (stroke (width 0.1) (type solid)) (fill yes) (layer "{l}.Fab") {u7})
  (fp_text user "PIN1" (at -2 0 {text_angle}) (layer "{l}.Fab") {u8_} {font})
  (pad "1" smd roundrect (at -0.8 0 {angle}) (size 0.9 0.95) (layers "{l}.Cu" "{l}.Paste" "{l}.Mask") (roundrect_rratio 0.25) {u9})
  (pad "2" thru_hole circle (at 0.8 {p05} {angle}) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") {u10})
)
"#,
        ry = y(-4.0),
        vy = y(4.0),
        m07 = y(-0.7),
        m3 = y(-3.0),
        p3 = y(3.0),
        p1 = y(1.0),
        p2 = y(2.0),
        p25 = y(2.5),
        p15 = y(1.5),
        p05 = y(0.5),
        text_angle = if back { angle + 180.0 } else { angle },
    )
}

fn board_source(footprints: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (13 "F.Paste" user) (15 "B.Paste" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (1 "F.Mask" user) (3 "B.Mask" user) (35 "F.Fab" user) (33 "B.Fab" user) (31 "F.CrtYd" user) (29 "B.CrtYd" user) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 200 200) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "11111111-0000-0000-0000-000000000000"))
{footprints})
"#
    )
}

fn replaced(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "fixture has no `{from}`:\n{src}");
    src.replacen(from, to, 1)
}

/// `src` with `node` added as the last child of the footprint.
fn with_node(src: &str, node: &str) -> String {
    let body = src.trim_end().strip_suffix(')').unwrap();
    format!("{body}  {node}\n)\n")
}

fn library() -> Footprint {
    ticad_model::read::read_footprint_file(&library_source("Part")).unwrap().0
}

fn placed(src: &str) -> Footprint {
    let tree = ticad_sexpr::parse(&board_source(src)).unwrap();
    ticad_model::read::from_sexpr(&tree).unwrap().footprints.iter().next().unwrap().clone()
}

fn find<'a>(d: &'a [Difference], item: &str, property: &str) -> &'a Difference {
    d.iter()
        .find(|x| x.item == item && x.property == property)
        .unwrap_or_else(|| panic!("no `{item}` `{property}` in {d:#?}"))
}

fn changed(library: &str, board: &str) -> Change {
    Change::Changed { library: library.into(), board: board.into() }
}

// req: REQ_LIB_108
#[test]
fn req_lib_108_moved_pad_and_changed_text_listed_with_values() {
    // Front at the library's orientation, and on the back at an odd angle: the values are those
    // of the normalised footprint either way.
    for (angle, back) in [(0.0, false), (135.0, true), (30.0, false)] {
        let src = placed_source("TestLib:Part", 1, (50.0, 60.0), angle, back);
        let y = if back { "-0.5" } else { "0.5" };
        let src = replaced(&src, &format!("(at 0.8 {y} {angle})"), &format!("(at 0.9 {y} {angle})"));
        let src = replaced(&src, "user \"PIN1\"", "user \"PIN9\"");
        let d = compare(&placed(&src), &library(), &Tolerance::default());
        assert_eq!(d.len(), 2, "angle {angle} back {back}: {d:#?}");

        let pad = find(&d, "pad 2", "position");
        assert_eq!(pad.change, changed("(0.8, 0.5) mm", "(0.9, 0.5) mm"));
        assert!(pad.check, "a moved pad is a library mismatch");
        assert_eq!(pad.summary(), "pad 2 position differs");

        let text = find(&d, "text on F.Fab", "content");
        assert_eq!(text.change, changed("\"PIN1\"", "\"PIN9\""));
        assert!(!text.check, "KiCad does not call a changed text a mismatch");
    }
}

// req: REQ_LIB_108
#[test]
fn req_lib_108_added_and_removed_items_listed() {
    let src = placed_source("TestLib:Part", 1, (50.0, 60.0), 0.0, false);
    let src = replaced(&src, "(pad \"2\"", "(pad \"3\"");
    let src = with_node(&src, "(fp_line (start 0 0) (end 1 1) (stroke (width 0.12) (type solid)) (layer \"F.Fab\"))");
    let d = compare(&placed(&src), &library(), &Tolerance::default());
    assert!(matches!(find(&d, "pad 2", "item").change, Change::Removed(_)), "{d:#?}");
    assert!(matches!(find(&d, "pad 3", "item").change, Change::Added(_)), "{d:#?}");
    assert_eq!(
        find(&d, "line on F.Fab", "item").change,
        Change::Added("line (0, 0) to (1, 1) mm, width 0.12 mm".into())
    );
    assert_eq!(d.len(), 3, "{d:#?}");
}

// req: REQ_LIB_108
#[test]
fn req_lib_108_within_tolerance_is_no_difference() {
    let tol = Tolerance::default();
    // Reference, value, position, rotation and side are instance data.
    for (angle, back) in [(0.0, false), (90.0, false), (33.3, false), (0.0, true), (217.0, true)] {
        let src = placed_source("TestLib:Part", 7, (12.345678, 99.0), angle, back);
        let d = compare(&placed(&src), &library(), &tol);
        assert!(d.is_empty(), "angle {angle} back {back}: {d:#?}");
    }
    let base = placed_source("TestLib:Part", 1, (50.0, 60.0), 30.0, false);
    let near = replaced(&base, "(at 0.8 0.5 30)", "(at 0.800005 0.5 30)");
    assert_eq!(compare(&placed(&near), &library(), &tol), vec![]);

    let far = replaced(&base, "(at 0.8 0.5 30)", "(at 0.801 0.5 30)");
    let far = replaced(&far, "(size 0.9 0.95)", "(size 0.901 0.95)");
    let d = compare(&placed(&far), &library(), &tol);
    assert_eq!(d.len(), 2, "{d:#?}");
    assert_eq!(find(&d, "pad 1", "size").change, changed("0.9 x 0.95 mm", "0.901 x 0.95 mm"));
    assert_eq!(compare(&placed(&far), &library(), &Tolerance::within(10_000)), vec![]);
}

// req: REQ_LIB_108
#[test]
fn req_lib_108_user_text_under_a_field_is_still_compared() {
    // The library draws its own text where the value field also is; the board moved the value.
    let text = "(fp_text user \"HERE\" (at 0 4 0) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))";
    let lib = with_node(&library_source("Part"), text);
    let lib = ticad_model::read::read_footprint_file(&lib).unwrap().0;
    let src = with_node(&placed_source("TestLib:Part", 1, (50.0, 60.0), 0.0, false), text);
    let src = replaced(&src, "\"4k7\" (at 0 4 0)", "\"4k7\" (at 3 5 0)");
    assert_eq!(compare(&placed(&src), &lib, &Tolerance::default()), vec![]);
}

/// A board directory with a library table naming `CmpLib`, one footprint file per name.
fn write_project(dir: &Path, names: &[&str], board: &str) -> PathBuf {
    let pretty = dir.join("CmpLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    for name in names {
        std::fs::write(pretty.join(format!("{name}.kicad_mod")), library_source(name)).unwrap();
    }
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table (version 7) (lib (name \"CmpLib\") (type \"KiCad\") (uri \"${KIPRJMOD}/CmpLib.pretty\") (options \"\") (descr \"\")))\n",
    )
    .unwrap();
    let pcb = dir.join("b.kicad_pcb");
    std::fs::write(&pcb, board).unwrap();
    pcb
}

fn run(e: &mut Engine, p: Params) -> (bool, String) {
    let r = registry().invoke(e, "lib.compare", p);
    (!r.is_error, r.text)
}

fn rows(text: &str, reference: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|l| l.split('\t').map(str::to_owned).collect::<Vec<_>>())
        .filter(|c| c.first().is_some_and(|r| r == reference))
        .collect()
}

// req: REQ_BRD_183
#[test]
fn req_brd_183_report_lists_each_differing_footprint_with_differences() {
    let dir = TempDir::new("ticad-fp-compare-report");
    let r1 = placed_source("CmpLib:Same", 1, (20.0, 20.0), 90.0, false);
    let r2 = replaced(
        &placed_source("CmpLib:Moved", 2, (40.0, 20.0), 0.0, false),
        "(at 0.8 0.5 0)",
        "(at 0.9 0.5 0)",
    );
    let r3 = replaced(
        &placed_source("CmpLib:Text", 3, (60.0, 20.0), 0.0, true),
        "user \"PIN1\"",
        "user \"PIN9\"",
    );
    let pcb = write_project(&dir.0, &["Same", "Moved", "Text"], &board_source(&format!("{r1}{r2}{r3}")));
    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    let rev = e.s().unwrap().rev();

    let (ok, text) = run(&mut e, Params::new());
    assert!(ok, "{text}");
    assert!(text.starts_with("2 of 3 compared footprints differ from their library source\n"), "{text}");
    assert!(text.contains("\nreference\tlibrary item\titem\tproperty\tlibrary\tboard\n"), "{text}");
    assert!(rows(&text, "R1").is_empty(), "{text}");
    assert_eq!(
        rows(&text, "R2"),
        vec![vec!["R2", "CmpLib:Moved", "pad 2", "position", "(0.8, 0.5) mm", "(0.9, 0.5) mm"]],
        "{text}"
    );
    assert_eq!(
        rows(&text, "R3"),
        vec![vec!["R3", "CmpLib:Text", "text on F.Fab", "content", "\"PIN1\"", "\"PIN9\""]],
        "{text}"
    );

    let (ok, text) = run(&mut e, Params::new().text("scope", "R3"));
    assert!(ok && rows(&text, "R2").is_empty() && rows(&text, "R3").len() == 1, "{text}");
    assert!(text.starts_with("1 of 1 compared footprints differ"), "{text}");

    // A footprint's uuid names it too (a DRC marker holds uuids).
    let (ok, text) = run(&mut e, Params::new().text("scope", "00000000-0000-0000-0000-000000000002"));
    assert!(ok && rows(&text, "R2").len() == 1 && rows(&text, "R3").is_empty(), "{text}");

    let (ok, text) = run(&mut e, Params::new().with("limit", Value::Int(1)));
    assert!(ok && text.contains("1 more differences"), "{text}");

    let (ok, text) = run(&mut e, Params::new().with("tolerance", Value::Length(1_000_000)));
    assert!(ok && rows(&text, "R2").is_empty(), "{text}");

    let (ok, text) = run(&mut e, Params::new().text("scope", "R9"));
    assert!(!ok && text.contains("R9"), "{text}");
    let (ok, text) = run(&mut e, Params::new().text("scope", "selection"));
    assert!(!ok && text.contains("selected"), "{text}");
    assert_eq!(e.s().unwrap().rev(), rev, "lib.compare changes nothing");
}

// req: REQ_BRD_183
#[test]
fn req_brd_183_missing_library_item_reported() {
    let dir = TempDir::new("ticad-fp-compare-missing");
    let r1 = placed_source("CmpLib:Same", 1, (20.0, 20.0), 0.0, false);
    let r2 = placed_source("CmpLib:Gone", 2, (40.0, 20.0), 0.0, false);
    let r3 = placed_source("CmpLib:Broken", 3, (60.0, 20.0), 0.0, false);
    let pcb = write_project(&dir.0, &["Same"], &board_source(&format!("{r1}{r2}{r3}")));
    std::fs::write(dir.0.join("CmpLib.pretty/Broken.kicad_mod"), "(not a footprint").unwrap();
    let mut e = Engine::new();
    e.open(&pcb).unwrap();

    let (ok, text) = run(&mut e, Params::new());
    assert!(ok, "{text}");
    assert_eq!(rows(&text, "R2"), vec![vec!["R2", "CmpLib:Gone", "library item", "not found", "", ""]], "{text}");
    let broken = rows(&text, "R3");
    assert_eq!(broken.len(), 1, "{text}");
    assert_eq!(&broken[0][2..4], ["library item", "unreadable"], "{text}");
    assert!(rows(&text, "R1").is_empty(), "{text}");
    assert!(text.contains("2 library items not found or unreadable"), "{text}");

    // The stage 2 check reports them under its own id, once each.
    let v = e.check_library_footprints(&[], DrcMode::Batch).unwrap();
    let kinds: Vec<&str> = v.iter().map(|v| v.kind).collect();
    assert_eq!(kinds, ["lib_footprint_issues", "lib_footprint_issues"], "{v:#?}");
}

/// What kicad-cli and ticad each flag, as (footprint name, check id).
type Flags = BTreeSet<(String, String)>;

fn kicad_flags(dir: &Path, pcb: &Path, uuids: &[(String, String)]) -> Option<Flags> {
    let report = dir.join("kicad-drc.json");
    let out = match Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--severity-all", "--output"])
        .arg(&report)
        .arg(pcb)
        // Only the project's library table: the user's global table plays no part.
        .env("KICAD_CONFIG_HOME", dir.join("kicad-config"))
        .output()
    {
        Ok(out) => out,
        Err(e) => {
            eprintln!("kicad-cli not available, the parity check is skipped: {e}");
            return None;
        }
    };
    assert!(out.status.success(), "kicad-cli failed: {}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let mut flags = Flags::new();
    for v in json["violations"].as_array().unwrap() {
        let kind = v["type"].as_str().unwrap();
        if !kind.starts_with("lib_footprint") {
            continue;
        }
        let uuid = v["items"][0]["uuid"].as_str().unwrap();
        let name = &uuids.iter().find(|(_, u)| u == uuid).expect("a footprint").0;
        flags.insert((name.clone(), kind.to_owned()));
    }
    Some(flags)
}

// req: REQ_BRD_183
#[test]
fn library_mismatch_parity_with_kicad_cli() {
    type Edit = Box<dyn Fn(&str) -> String>;
    fn keep() -> Edit {
        Box::new(str::to_owned)
    }
    fn swap(from: &'static str, to: &'static str) -> Edit {
        Box::new(move |s| replaced(s, from, to))
    }
    fn add(node: &'static str) -> Edit {
        Box::new(move |s| with_node(s, node))
    }
    let pad1 = "(roundrect_rratio 0.25)";
    // (name, angle, back, edit of the placed footprint)
    let cases: Vec<(&str, f64, bool, Edit)> = vec![
        ("same", 0.0, false, keep()),
        ("same_rot", 30.0, false, keep()),
        ("same_back", 135.0, true, keep()),
        ("same_back0", 0.0, true, keep()),
        ("pad_moved", 0.0, false, swap("(at 0.8 0.5 0)", "(at 0.9 0.5 0)")),
        ("pad_moved_back", 135.0, true, swap("(at 0.8 -0.5 135)", "(at 0.9 -0.5 135)")),
        ("pad_moved_5nm", 0.0, false, swap("(at 0.8 0.5 0)", "(at 0.800005 0.5 0)")),
        ("pad_moved_1um", 0.0, false, swap("(at 0.8 0.5 0)", "(at 0.801 0.5 0)")),
        ("pad_size", 0.0, false, swap("(size 0.9 0.95)", "(size 0.900001 0.95)")),
        ("pad_angle", 0.0, false, swap("(at -0.8 0 0)", "(at -0.8 0 90)")),
        ("pad_number", 0.0, false, swap("(pad \"2\"", "(pad \"3\"")),
        ("pad_shape", 0.0, false, swap("smd roundrect", "smd rect")),
        ("pad_ratio", 0.0, false, swap(pad1, "(roundrect_rratio 0.2)")),
        ("pad_layers", 0.0, false, swap("\"F.Cu\" \"F.Paste\" \"F.Mask\"", "\"F.Cu\" \"F.Mask\"")),
        ("pad_type", 0.0, false, swap("thru_hole circle", "np_thru_hole circle")),
        ("drill", 0.0, false, swap("(drill 0.8)", "(drill 0.9)")),
        ("fab_property", 0.0, false, swap(pad1, "(roundrect_rratio 0.25) (property pad_prop_heatsink)")),
        ("die_length", 0.0, false, swap(pad1, "(roundrect_rratio 0.25) (die_length 1)")),
        ("unused_layers", 0.0, false, swap("(drill 0.8)", "(drill 0.8) (remove_unused_layers yes)")),
        ("pad_overrides", 0.0, false, swap(pad1, "(roundrect_rratio 0.25) (clearance 0.3) (solder_mask_margin 0.1) (solder_paste_margin 0.1) (zone_connect 0) (thermal_gap 0.3)")),
        ("fp_overrides", 0.0, false, swap("(attr smd)", "(attr smd) (clearance 0.3) (solder_mask_margin 0.1) (solder_paste_margin_ratio 0.1) (zone_connect 0)")),
        ("excluded", 0.0, false, swap("(attr smd)", "(attr smd exclude_from_pos_files exclude_from_bom dnp allow_missing_courtyard)")),
        ("mount", 0.0, false, swap("(attr smd)", "(attr through_hole)")),
        ("bridges", 0.0, false, swap("(attr smd)", "(attr smd allow_soldermask_bridges)")),
        ("net_tie", 0.0, false, swap("(attr smd)", "(attr smd) (net_tie_pad_groups \"1,2\")")),
        ("line_moved", 0.0, false, swap("(end 1.5 -0.7)", "(end 1.501 -0.7)")),
        ("line_reversed", 0.0, false, swap("(start -1.5 -0.7) (end 1.5 -0.7)", "(start 1.5 -0.7) (end -1.5 -0.7)")),
        ("line_width", 0.0, false, swap("(width 0.12)", "(width 0.3)")),
        ("line_layer", 0.0, false, swap("(layer \"F.SilkS\") (uuid \"00000000-0000-0000-0003", "(layer \"F.Fab\") (uuid \"00000000-0000-0000-0003")),
        ("line_added", 0.0, false, add("(fp_line (start 0 0) (end 1 1) (stroke (width 0.12) (type solid)) (layer \"F.Fab\"))")),
        ("line_twice", 0.0, false, add("(fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer \"F.SilkS\"))")),
        ("circle_radius", 0.0, false, swap("(end 0.5 2.5)", "(end 0.6 2.5)")),
        ("circle_filled", 0.0, false, swap("(fill no) (layer \"F.Fab\")", "(fill yes) (layer \"F.Fab\")")),
        ("arc_mid", 0.0, false, swap("(mid 0 2)", "(mid 0 2.2)")),
        ("poly_point", 0.0, false, swap("(xy 2.5 1.5)", "(xy 2.5 1.6)")),
        ("zone_added", 0.0, false, add("(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"22222222-0000-0000-0000-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 1 0) (xy 1 1))))")),
        ("text_changed", 0.0, false, swap("user \"PIN1\"", "user \"PIN9\"")),
        ("text_moved", 0.0, false, swap("(at -2 0 0)", "(at -2 1 0)")),
        ("text_added", 0.0, false, add("(fp_text user \"EXTRA\" (at 0 1 0) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))")),
        ("user_field", 0.0, false, add("(property \"MPN\" \"abc\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))")),
    ];

    let dir = TempDir::new("ticad-fp-compare-parity");
    let mut footprints = String::new();
    let mut uuids = Vec::new();
    let mut names = Vec::new();
    let others = [("gone", "CmpLib:NoSuchItem"), ("no_library", "CmpNoSuchLib:Part")];
    for (i, (name, angle, back, edit)) in cases.iter().enumerate() {
        let n = i + 1;
        let at = (((i % 8) * 20 + 10) as f64, ((i / 8) * 20 + 10) as f64);
        footprints.push_str(&edit(&placed_source(&format!("CmpLib:{name}"), n, at, *angle, *back)));
        uuids.push(((*name).to_owned(), format!("00000000-0000-0000-0000-{n:012}")));
        names.push(*name);
    }
    for (i, (name, lib_id)) in others.iter().enumerate() {
        let n = cases.len() + i + 1;
        footprints.push_str(&placed_source(lib_id, n, ((i * 20 + 10) as f64, 170.0), 0.0, false));
        uuids.push(((*name).to_owned(), format!("00000000-0000-0000-0000-{n:012}")));
    }
    let pcb = write_project(&dir.0, &names, &board_source(&footprints));
    std::fs::write(dir.0.join("b.kicad_pro"), "{\"meta\":{\"filename\":\"b.kicad_pro\",\"version\":1}}\n").unwrap();

    // ticad first: kicad-cli writes a project-local settings file beside the board.
    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    let ticad: Flags = e
        .check_library_footprints(&[], DrcMode::Batch)
        .unwrap()
        .iter()
        .map(|v| {
            let name = &uuids.iter().find(|(_, u)| *u == v.item_uuids[0]).expect("a footprint").0;
            (name.clone(), v.kind.to_owned())
        })
        .collect();
    drop(e);
    let Some(kicad) = kicad_flags(&dir.0, &pcb, &uuids) else { return };
    let only_kicad: Vec<_> = kicad.difference(&ticad).collect();
    let only_ticad: Vec<_> = ticad.difference(&kicad).collect();
    assert!(only_kicad.is_empty() && only_ticad.is_empty(), "only KiCad: {only_kicad:?}\nonly ticad: {only_ticad:?}");
    // The fixtures exercise both outcomes.
    assert!(kicad.len() > 20 && kicad.len() < cases.len(), "{kicad:?}");
}
