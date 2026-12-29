//! Batch library format upgrade (T3.159, REQ_LIB_083).

use std::path::{Path, PathBuf};
use ticad_lib::table::{LibTable, Resolver, TableEntry};
use ticad_lib::upgrade::{self, Outcome, Target, UpgradeReport};
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::board::Shape;
use ticad_model::par::NoCtx;
use ticad_model::{Footprint, GraphicGeom, PadShape, Point};
use ticad_project::PathVars;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-upgrade-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

/// The KiCad 5 `module` form: unquoted names, `tedit`/`tstamp`, `fp_text` designators, arcs as
/// centre, start and angle, `width` strokes, polygons filled by default and a model in inches.
const MODULE: &str = r#"(module Old_SOT (layer F.Cu) (tedit 5A02E8C5)
  (descr "old part")
  (tags "sot old")
  (autoplace_cost90 1)
  (solder_paste_ratio -0.1)
  (fp_text reference REF** (at 0 -2.5) (layer F.SilkS)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (fp_text value Old_SOT (at 0 2.5) (layer F.Fab) hide
    (effects (font (size 1 1) (thickness 0.15) bold))
  )
  (fp_text user hide (at 0 0 90 unlocked) (layer F.Fab)
    (effects (font (size 0.5 0.5) (thickness 0.08)))
  )
  (fp_line (start -1.5 -1) (end 1.5 -1) (layer F.SilkS) (width 0.12) (tstamp 5A02E8C5))
  (fp_arc (start 0 0) (end 1 0) (angle 90) (layer F.SilkS) (width 0.12))
  (fp_poly (pts (xy -0.5 -0.5) (xy 0.5 -0.5) (xy 0 0.5)) (layer F.Cu) (width 0.1))
  (pad 1 smd rect (at -1 0.5) (size 0.8 0.9) (layers F.Cu F.Paste F.Mask))
  (pad 2 thru_hole circle (at 1 0.5 45) (size 1.6 1.6) (drill 0.8) (layers *.Cu *.Mask) (thermal_width 0.4))
  (pad 3 smd custom (at 0 -0.5) (size 0.4 0.4) (layers F.Cu F.Mask)
    (options (clearance outline) (anchor rect))
    (primitives
      (gr_poly (pts (xy -0.3 -0.3) (xy 0.3 -0.3) (xy 0 0.3)) (width 0))
      (gr_arc (start 0 0) (end 0.5 0) (angle -90) (width 0.1))
    ))
  (model ${KISYS3DMOD}/Package.3dshapes/SOT.wrl
    (at (xyz 0.1 -0.05 0))
    (scale (xyz 1 1 1))
    (rotate (xyz 0 0 90))
  )
)
"#;

/// A KiCad 7 footprint file: quoted strings, `fp_text` designators and a model offset in mm.
const KICAD7: &str = r#"(footprint "R_0603" (version 20221018) (generator pcbnew)
  (layer "F.Cu")
  (descr "Resistor 0603")
  (property "Sheetfile" "HydraBus.kicad_sch")
  (property "Sheetname" "")
  (property "ki_keywords" "resistor")
  (property "ki_description" "from the symbol")
  (property "Field4" "bare")
  (solder_mask_margin 0)
  (attr smd)
  (fp_text reference "REF**" (at 0 -1.43) (layer "F.SilkS")
    (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 2b25e886-ded1-450a-ada1-ece4208052e4)
  )
  (fp_text value "R_0603" (at 0 1.43) (layer "F.Fab")
    (effects (font (size 1 1) (thickness 0.15)))
    (tstamp 0a3d9c1b-3a3f-4a0a-9f9e-6a3b0c0a9a01)
  )
  (fp_text user "${REFERENCE}" (at 0 0) (layer "F.Fab")
    (effects (font (size 0.4 0.4) (thickness 0.06)))
    (tstamp 7d8a1a4a-37a3-4b80-9a52-52f7a5a6b001)
  )
  (fp_line (start -0.237 -0.522) (end 0.237 -0.522)
    (stroke (width 0.12) (type solid)) (layer "F.SilkS") (tstamp 9b5c0f44-1b2a-4c61-8a43-06d1a2b3c001))
  (fp_rect (start -1.48 -0.73) (end 1.48 0.73)
    (stroke (width 0.05) (type default)) (fill none) (layer "F.CrtYd") (tstamp 9b5c0f44-1b2a-4c61-8a43-06d1a2b3c002))
  (pad "1" smd roundrect (at -0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)
    (tstamp 9b5c0f44-1b2a-4c61-8a43-06d1a2b3c003))
  (pad "2" smd roundrect (at 0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25)
    (tstamp 9b5c0f44-1b2a-4c61-8a43-06d1a2b3c004))
  (model "${KICAD7_3DMODEL_DIR}/R_0603.wrl"
    (offset (xyz 0 0 0))
    (scale (xyz 1 1 1))
    (rotate (xyz 0 0 0))
  )
)
"#;

/// Already in the current format, in a layout no writer of ticad's would produce.
const CURRENT: &str = "(footprint \"Current\"  (version 20241229) (generator \"pcbnew\")\n(layer \"F.Cu\") )\n";

/// Newer than what ticad writes: never taken back to an older version.
const NEWER: &str = "(footprint \"Newer\" (version 20260206) (generator \"pcbnew\") (layer \"F.Cu\"))\n";

fn library(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(format!("{name}.pretty"));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir
}

fn target(nickname: &str, dir: &Path) -> Target {
    Target { nickname: nickname.to_owned(), location: Ok(dir.to_owned()) }
}

fn run(targets: &[Target], dry_run: bool) -> UpgradeReport {
    upgrade::upgrade(targets, dry_run, &NoCtx)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// Every file of a directory with its bytes, hidden ones included.
fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
        .collect();
    v.sort();
    v
}

fn outcome<'a>(report: &'a UpgradeReport, library: &str, name: &str) -> &'a Outcome {
    let lib = report.libraries.iter().find(|l| l.nickname == library).unwrap();
    &lib.files.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{library}:{name} is not reported")).outcome
}

/// A footprint without the identifiers, which an upgrade may spell differently.
fn without_ids(mut f: Footprint) -> Footprint {
    f.uuid.clear();
    f.pads.iter_mut().for_each(|p| p.uuid.clear());
    for g in &mut f.graphics {
        g.uuid.clear();
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.uuid.clear();
        }
    }
    f
}

// req: REQ_LIB_083
#[test]
fn req_lib_083_old_version_footprints_rewritten_in_current_format() {
    let tmp = tmp_dir("rewrite");
    let dir = library(
        &tmp.0,
        "old",
        &[("Old_SOT.kicad_mod", MODULE), ("R_0603.kicad_mod", KICAD7), ("Current.kicad_mod", CURRENT), ("Newer.kicad_mod", NEWER)],
    );
    let report = run(&[target("old", &dir)], false);
    assert_eq!(*outcome(&report, "old", "Old_SOT"), Outcome::Upgraded, "{}", report.to_text());
    assert_eq!(*outcome(&report, "old", "R_0603"), Outcome::Upgraded, "{}", report.to_text());
    assert_eq!(*outcome(&report, "old", "Current"), Outcome::Unchanged);
    assert_eq!(*outcome(&report, "old", "Newer"), Outcome::Unchanged);
    assert_eq!(read(&dir.join("Current.kicad_mod")), CURRENT, "a current file is not touched");
    assert_eq!(read(&dir.join("Newer.kicad_mod")), NEWER, "a newer file is not touched");

    for name in ["Old_SOT", "R_0603"] {
        let text = read(&dir.join(format!("{name}.kicad_mod")));
        assert!(text.starts_with(&format!("(footprint \"{name}\"\n\t(version 20241229)\n\t(generator \"ticad\")\n")), "{text}");
        for gone in ["tstamp", "tedit", "fp_text reference", "fp_text value", "(module", "autoplace_cost", "solder_paste_ratio", "thermal_width"] {
            assert!(!text.contains(gone), "{name} still has {gone}: {text}");
        }
        assert!(text.contains("(property \"Reference\" \"REF**\""), "{text}");
        assert!(text.contains("(property \"Value\""), "{text}");
        assert!(text.contains("(stroke"), "{text}");
    }
    let sot = read(&dir.join("Old_SOT.kicad_mod"));
    // The model the board model does not hold is kept, its offset now in mm.
    assert!(sot.contains("(model \"${KISYS3DMOD}/Package.3dshapes/SOT.wrl\""), "{sot}");
    assert!(sot.contains("(offset\n\t\t\t(xyz 2.54 -1.27 0)"), "{sot}");
    assert!(sot.contains("(attr through_hole)"), "a KiCad 5 footprint without attributes is through-hole: {sot}");
    assert!(sot.contains("(layers \"F.Cu\" \"F.Paste\" \"F.Mask\")"), "{sot}");

    // Everything loads through the library, and a second run finds nothing to do.
    let lib = PrettyLibrary::open(&dir);
    for name in lib.list().unwrap() {
        lib.load(&name).unwrap();
    }
    assert_eq!(lib.list().unwrap().len(), 4, "no temporary file is left: {:?}", contents(&dir).iter().map(|c| &c.0).collect::<Vec<_>>());
    assert_eq!(contents(&dir).len(), 4);
    let again = run(&[target("old", &dir)], false);
    assert_eq!((again.upgraded(), again.unchanged(), again.failed()), (0, 4, 0), "{}", again.to_text());
}

// req: REQ_LIB_083
#[test]
fn req_lib_083_batch_report_counts() {
    let tmp = tmp_dir("report");
    let a = library(&tmp.0, "a", &[("Old_SOT.kicad_mod", MODULE), ("Broken.kicad_mod", "(footprint \"Broken\""), ("Current.kicad_mod", CURRENT)]);
    let b = library(&tmp.0, "b", &[("R_0603.kicad_mod", KICAD7), ("legacy.mod", "PCBNEW-LibModule-V1\n$EndLIBRARY\n")]);
    let locked = library(&tmp.0, "locked", &[("R_0603.kicad_mod", KICAD7)]);
    let writable = std::fs::metadata(&locked).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&locked, read_only).unwrap();

    // `all` takes every row of the tables, and says why it leaves one out.
    let mut project = LibTable::new();
    for (nickname, path) in [("a", &a), ("b", &b), ("locked", &locked), ("again", &a)] {
        project.add(TableEntry::new(nickname, path.to_str().unwrap())).unwrap();
    }
    let mut legacy = TableEntry::new("oldlib", tmp.0.join("parts.mod").to_str().unwrap());
    legacy.format = "Legacy".to_owned();
    project.add(legacy).unwrap();
    let mut off = TableEntry::new("off", b.to_str().unwrap());
    off.enabled = false;
    project.add(off).unwrap();
    let resolver = Resolver::new(LibTable::new(), project, PathVars::new(tmp.0.clone(), Default::default(), Default::default()));
    let targets = upgrade::targets(&resolver, &[]).unwrap();
    assert_eq!(upgrade::targets(&resolver, &["all".to_owned()]).unwrap().len(), targets.len());
    assert_eq!(upgrade::targets(&resolver, &["b".to_owned()]).unwrap().len(), 1);
    assert!(upgrade::targets(&resolver, &["nope".to_owned()]).unwrap_err().contains("nope"));

    let report = run(&targets, false);
    std::fs::set_permissions(&locked, writable).unwrap();
    assert_eq!((report.upgraded(), report.unchanged(), report.failed()), (2, 1, 2), "{}", report.to_text());
    assert_eq!(report.skipped(), 4, "{}", report.to_text());
    let why = |name: &str| report.libraries.iter().find(|l| l.nickname == name).unwrap().skipped.clone().unwrap();
    assert!(why("locked").contains("read-only"), "{}", why("locked"));
    assert!(why("oldlib").contains(".mod"), "{}", why("oldlib"));
    assert!(why("off").contains("disabled"), "{}", why("off"));
    assert!(why("again").contains('a'), "{}", why("again"));
    assert!(matches!(outcome(&report, "a", "Broken"), Outcome::Failed(_)));
    assert!(matches!(outcome(&report, "b", "legacy.mod"), Outcome::Failed(r) if r.contains("no reader")));
    assert_eq!(read(&a.join("Broken.kicad_mod")), "(footprint \"Broken\"", "a failed file is left as it was");
    assert_eq!(read(&locked.join("R_0603.kicad_mod")), KICAD7, "a read-only library is not written");

    let text = report.to_text();
    assert!(text.starts_with("2 upgraded, 1 unchanged, 2 failed, 4 libraries skipped"), "{text}");
    for line in ["upgraded a:Old_SOT", "upgraded b:R_0603", "failed a:Broken:", "failed b:legacy.mod:", "skipped locked:"] {
        assert!(text.contains(line), "no line `{line}` in {text}");
    }
}

// req: REQ_LIB_083
#[test]
fn req_lib_083_dry_run_changes_nothing() {
    let tmp = tmp_dir("dry");
    let dir = library(&tmp.0, "d", &[("Old_SOT.kicad_mod", MODULE), ("R_0603.kicad_mod", KICAD7), ("Current.kicad_mod", CURRENT)]);
    let before = contents(&dir);
    let modified = std::fs::metadata(&dir).unwrap().modified().unwrap();
    let report = run(&[target("d", &dir)], true);
    assert_eq!((report.upgraded(), report.unchanged(), report.failed()), (2, 1, 0), "{}", report.to_text());
    assert!(report.to_text().starts_with("dry run: 2 would be upgraded, 1 unchanged, 0 failed"), "{}", report.to_text());
    assert!(report.to_text().contains("would upgrade d:Old_SOT"), "{}", report.to_text());
    assert_eq!(contents(&dir), before);
    assert_eq!(std::fs::metadata(&dir).unwrap().modified().unwrap(), modified, "nothing was even made and removed");
}

/// What KiCad takes an old file to mean without saying, which the current version must say.
const IMPLIED: &str = r#"(module Implied (layer B.Cu) (tedit 5A02E8C5)
  (tags "net tie")
  (clearance 0)
  (solder_paste_margin -0.05)
  (property "Field4" "bare")
  (property "ki_description" "from the symbol")
  (fp_text reference REF** (at 0 -2.5) (layer B.SilkS)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (fp_text value ~RESET~ (at 0 2.5) (layer B.Fab)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (fp_text user locked PCB~EDGE (at 0 5) (layer B.Fab)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (fp_text user "~CS A~~B ~) x" (at 0 7) (layer B.Fab)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (fp_text user ~ (at 0 9) (layer B.Fab)
    (effects (font (size 1 1) (thickness 0.15)))
  )
  (pad 1 smd rect (at -1 0) (size 0.8 0.9) (layers B.Cu) (solder_mask_margin 0))
  (pad 2 smd custom (at 1 0) (size 0.4 0.4) (layers B.Cu)
    (options (clearance outline) (anchor circle))
    (primitives (gr_poly (pts (xy -0.3 -0.3) (xy 0.3 -0.3) (xy 0 0.3)) (width 0))))
)
"#;

// req: REQ_LIB_083
#[test]
fn upgraded_footprint_keeps_old_properties_hidden() {
    let tmp = tmp_dir("hidden");
    let dir = library(&tmp.0, "h", &[("R_0603.kicad_mod", KICAD7)]);
    let report = run(&[target("h", &dir)], false);
    assert_eq!(report.upgraded(), 1, "{}", report.to_text());

    let text = read(&dir.join("R_0603.kicad_mod"));
    // As KiCad's own upgrade has them: the sheet is not a property, the symbol's keywords go and
    // its description is the Description field.
    assert!(text.contains("(sheetfile \"HydraBus.kicad_sch\")"), "{text}");
    for gone in ["\"Sheetfile\"", "Sheetname", "sheetname", "ki_keywords", "ki_description", "solder_mask_margin"] {
        assert!(!text.contains(gone), "still has {gone}: {text}");
    }
    assert!(text.contains("(property \"Description\" \"from the symbol\""), "{text}");

    let f = PrettyLibrary::open(&dir).load("R_0603").unwrap();
    for name in ["Description", "Field4"] {
        let field = f.fields.iter().find(|x| x.name == name).unwrap_or_else(|| panic!("no field {name}: {text}"));
        assert!(!field.visible, "{name} is shown: {text}");
    }
    let shown: Vec<&str> = f
        .graphics
        .iter()
        .filter_map(|g| match &g.geom {
            GraphicGeom::Text { item, .. } => Some(item.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, ["REF**", "R_0603", "${REFERENCE}"], "{text}");
}

// req: REQ_LIB_083
#[test]
fn upgraded_footprint_keeps_old_version_meaning() {
    let tmp = tmp_dir("implied");
    let dir = library(&tmp.0, "i", &[("Implied.kicad_mod", IMPLIED)]);
    let report = run(&[target("i", &dir)], false);
    assert_eq!(report.upgraded(), 1, "{}", report.to_text());

    let text = read(&dir.join("Implied.kicad_mod"));
    let f = PrettyLibrary::open(&dir).load("Implied").unwrap();
    let shown: Vec<&str> = f
        .graphics
        .iter()
        .filter_map(|g| match &g.geom {
            GraphicGeom::Text { item, .. } => Some(item.text.as_str()),
            _ => None,
        })
        .collect();
    // The overbars in the notation of the current version, as KiCad converts them.
    assert_eq!(f.value, "~{RESET}", "{text}");
    for want in ["~{RESET}", "PCB~{EDGE}", "~{CS} A~B ~{}) x", "~"] {
        assert!(shown.contains(&want), "no text {want} in {shown:?}: {text}");
    }
    assert!(text.contains("(locked yes)") && !text.contains("\"locked\""), "{text}");
    // No attributes meant through-hole, whatever the pads are.
    assert!(text.contains("(attr through_hole)"), "{text}");
    // A custom field is on the footprint's side, the Description where KiCad has it.
    for want in ["(property \"Field4\" \"bare\"\n\t\t(at 0 0 0)\n\t\t(layer \"B.Fab\")", "(property \"Description\" \"from the symbol\"\n\t\t(at 0 0 0)\n\t\t(layer \"F.Fab\")"] {
        assert!(text.contains(want), "no {want} in {text}");
    }
    // A zero margin or clearance meant none; others are kept.
    assert!(!text.contains("(clearance 0)") && !text.contains("solder_mask_margin"), "{text}");
    assert!(text.contains("(solder_paste_margin -0.05)"), "{text}");
    assert!(text.contains("(net_tie_pad_groups \"1, 2\")"), "{text}");
    assert_eq!(f.pads[1].thermal_bridge_angle, Some(90.0), "{text}");
}

// req: REQ_LIB_083
#[test]
fn dry_run_skips_a_library_it_may_not_write() {
    let tmp = tmp_dir("access");
    let dir = library(&tmp.0, "x", &[("R_0603.kicad_mod", KICAD7)]);
    if ticad_platform::set_dir_owner_write_protected(&dir, true).unwrap() {
        let dry = run(&[target("x", &dir)], true);
        let real = run(&[target("x", &dir)], false);
        ticad_platform::set_dir_owner_write_protected(&dir, false).unwrap();
        for report in [dry, real] {
            assert_eq!((report.upgraded(), report.skipped()), (0, 1), "{}", report.to_text());
            assert!(report.libraries[0].skipped.as_deref().unwrap().contains("cannot be written"), "{}", report.to_text());
        }
        assert_eq!(read(&dir.join("R_0603.kicad_mod")), KICAD7);
    } else {
        ticad_platform::set_dir_owner_write_protected(&dir, false).unwrap();
    }
}

// req: REQ_LIB_083
#[test]
fn upgraded_footprint_geometry_unchanged() {
    let tmp = tmp_dir("geometry");
    let dir = library(&tmp.0, "g", &[("Old_SOT.kicad_mod", MODULE), ("R_0603.kicad_mod", KICAD7)]);
    let before = PrettyLibrary::open(&dir).load("R_0603").unwrap();
    let report = run(&[target("g", &dir)], false);
    assert_eq!(report.upgraded(), 2, "{}", report.to_text());

    let lib = PrettyLibrary::open(&dir);
    let after = lib.load("R_0603").unwrap();
    let (before, after) = (without_ids(before), without_ids(after));
    assert_eq!(after.pads, before.pads);
    assert_eq!(after.graphics, before.graphics);
    assert_eq!((after.reference, after.value, after.attrs), (before.reference, before.value, before.attrs));

    // The `module` form cannot be loaded as it is: its geometry is what the old format means.
    let p = |x: f64, y: f64| Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64);
    let sot = lib.load("Old_SOT").unwrap();
    let pads: Vec<_> = sot.pads.iter().map(|q| (q.number.as_str(), q.pos, q.size, q.angle)).collect();
    assert_eq!(
        pads,
        [("1", p(-1.0, 0.5), (800_000, 900_000), 0.0), ("2", p(1.0, 0.5), (1_600_000, 1_600_000), 45.0), ("3", p(0.0, -0.5), (400_000, 400_000), 0.0)]
    );
    assert_eq!(sot.mask_paste.paste_ratio, Some(-0.1));
    assert_eq!(sot.pads[1].thermal_bridge_width, Some(400_000));
    let shapes: Vec<&GraphicGeom> = sot.graphics.iter().map(|g| &g.geom).filter(|g| !matches!(g, GraphicGeom::Text { .. })).collect();
    assert_eq!(shapes[0], &GraphicGeom::Simple(Shape::Segment { a: p(-1.5, -1.0), b: p(1.5, -1.0) }));
    // Centre (0, 0), start (1, 0), 90 degrees: the arc ends a quarter turn away.
    let GraphicGeom::Simple(Shape::Arc { start, mid, end }) = shapes[1] else { panic!("{:?}", shapes[1]) };
    assert_eq!((*start, end.x, end.y.abs()), (p(1.0, 0.0), 0, 1_000_000));
    assert_eq!(mid.x.abs(), 707_107);
    assert!(sot.graphics.iter().any(|g| matches!(g.geom, GraphicGeom::Poly(_)) && g.filled), "KiCad 5 polygons are filled");
    assert!(sot.graphics.iter().all(|g| !matches!(g.geom, GraphicGeom::Poly(_)) || g.width == 100_000));
    // The hidden value stays hidden; the user text "hide" is a text, not a flag.
    let texts: Vec<&str> = sot.graphics.iter().filter_map(|g| match &g.geom {
        GraphicGeom::Text { item, .. } => Some(item.text.as_str()),
        _ => None,
    }).collect();
    assert_eq!(texts, ["REF**", "hide"]);
    let PadShape::Custom { prims, .. } = &sot.pads[2].shape else { panic!("{:?}", sot.pads[2].shape) };
    assert!(prims[0].filled);
    assert!(matches!(prims[1].geom, GraphicGeom::Simple(Shape::Arc { .. })));
}
