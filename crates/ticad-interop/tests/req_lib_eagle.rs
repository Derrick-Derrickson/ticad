//! Eagle `.lbr` library reader (T3.101, REQ_LIB_082). The fixture is written for these tests.

use std::path::{Path, PathBuf};

use ticad_interop::lib_eagle::{EagleLibrary, parse_lbr, parse_xml};
use ticad_interop::loss::LossKind;
use ticad_lib::{LibError, Library};
use ticad_model::{GraphicGeom, LayerId, PadKind, PadShape, Point, Shape};

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-eagle-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

const LBR: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE eagle SYSTEM "eagle.dtd">
<eagle version="9.6.2">
<drawing>
<settings><setting alwaysvectorfont="no"/></settings>
<grid distance="0.1" unitdist="mm" unit="mm" style="lines" multiple="1" display="no" altdistance="0.01" altunitdist="mm" altunit="mm"/>
<layers>
<layer number="1" name="Top" color="4" fill="1" visible="yes" active="yes"/>
<layer number="16" name="Bottom" color="1" fill="1" visible="yes" active="yes"/>
<layer number="21" name="tPlace" color="7" fill="1" visible="yes" active="yes"/>
<layer number="25" name="tNames" color="7" fill="1" visible="yes" active="yes"/>
<layer number="27" name="tValues" color="7" fill="1" visible="yes" active="yes"/>
<layer number="41" name="tRestrict" color="4" fill="10" visible="yes" active="yes"/>
<layer number="100" name="Mystery" color="7" fill="1" visible="yes" active="yes"/>
</layers>
<library>
<description>Test &lt;b&gt;parts&lt;/b&gt; &amp; more</description>
<packages>
<package name="R0603">
<description>&lt;b&gt;Resistor&lt;/b&gt; 0603 &amp;amp; friends</description>
<smd name="1" x="-0.8" y="0.5" dx="0.8" dy="0.9" layer="1"/>
<smd name="2" x="0.8" y="0.5" dx="0.8" dy="0.9" layer="1" roundness="50" rot="R90" cream="no"/>
<wire x1="-1.5" y1="1" x2="1.5" y2="1" width="0.127" layer="21"/>
<wire x1="1" y1="0" x2="0" y2="1" width="0.2" layer="21" curve="90"/>
<rectangle x1="-0.5" y1="-0.25" x2="0.5" y2="0.25" layer="51"/>
<circle x="0" y="0" radius="0.3" width="0" layer="21"/>
<text x="-1.5" y="1.5" size="1" layer="25" ratio="10">&gt;NAME</text>
<text x="-1.5" y="-1.5" size="0.8" layer="27">&gt;VALUE</text>
</package>
<package name="DIP4">
<description>Dual in-line</description>
<pad name="1" x="0" y="0" drill="0.8" diameter="1.6" shape="square"/>
<pad name="2" x="2.54" y="0" drill="0.8" diameter="1.6" shape="long" rot="R90"/>
<pad name="3" x="5.08" y="0" drill="0.8" shape="octagon"/>
<hole x="7.62" y="2" drill="1.2"/>
<polygon width="0.1" layer="21">
<vertex x="0" y="0"/>
<vertex x="1" y="0"/>
<vertex x="1" y="1"/>
</polygon>
</package>
<package name="LOSSY">
<description>Items the footprint cannot hold</description>
<smd name="A" x="0" y="0" dx="1" dy="1" layer="1"/>
<dimension x1="0" y1="0" x2="1" y2="0" x3="0.5" y3="1" textsize="1"/>
<wire x1="0" y1="0" x2="1" y2="1" width="0.1" layer="41"/>
<wire x1="0" y1="0" x2="1" y2="0" width="0.1" layer="100"/>
<wire x1="0" y1="2" x2="1" y2="2" width="0.1" layer="21" style="longdash"/>
<polygon width="0.1" layer="21">
<vertex x="0" y="0" curve="90"/>
<vertex x="1" y="1"/>
<vertex x="0" y="1"/>
</polygon>
</package>
</packages>
<symbols>
<symbol name="R"><wire x1="0" y1="0" x2="1" y2="0" width="0.1" layer="94"/></symbol>
</symbols>
<devicesets>
<deviceset name="R"><gates><gate name="G$1" symbol="R" x="0" y="0"/></gates></deviceset>
</devicesets>
</library>
</drawing>
</eagle>
"##;

fn write_lbr(dir: &Path) -> PathBuf {
    let p = dir.join("test.lbr");
    std::fs::write(&p, LBR).unwrap();
    p
}

fn nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn close(a: Point, x_mm: f64, y_mm: f64) -> bool {
    (a.x - nm(x_mm)).abs() <= 2 && (a.y - nm(y_mm)).abs() <= 2
}

// req: REQ_LIB_082
#[test]
fn req_lib_082_eagle_lbr_listed_and_loaded_in_place() {
    let tmp = tmp_dir("listed");
    let path = write_lbr(&tmp.0);
    let before = std::fs::read(&path).unwrap();

    // A library table entry of type eagle, as KiCad's fp-lib-table writes it.
    let table = ticad_sexpr::parse(&format!(
        "(fp_lib_table (lib (name \"eagle_test\") (type \"Eagle\") (uri \"{}\") (options \"\") (descr \"\")))",
        path.display()
    ))
    .unwrap();
    let entry = table.children("lib").next().unwrap();
    let lib = EagleLibrary::from_table_entry(entry.child_str("type").unwrap(), entry.child_str("uri").unwrap()).unwrap();
    assert!(EagleLibrary::from_table_entry("kicad", "x").is_err());

    assert!(lib.is_read_only());
    assert_eq!(lib.list().unwrap(), vec!["DIP4", "LOSSY", "R0603"]);
    let fp = lib.load("R0603").unwrap();
    assert_eq!(fp.lib_id, "R0603");
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.description, "Resistor 0603 & friends");
    assert!(matches!(lib.load("nope"), Err(LibError::NotFound(_))));

    // Read-only: save and delete refuse and the file is untouched.
    assert!(matches!(lib.save("R0603", &fp), Err(LibError::ReadOnly(_))));
    assert!(matches!(lib.delete("R0603"), Err(LibError::ReadOnly(_))));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // In place: an edit of the file shows on the next call, with no conversion step.
    let edited = LBR.replace("<package name=\"DIP4\">", "<package name=\"DIP4B\">");
    std::fs::write(&path, edited).unwrap();
    assert_eq!(lib.list().unwrap(), vec!["DIP4B", "LOSSY", "R0603"]);
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn eagle_package_geometry_matches_fixture() {
    let tmp = tmp_dir("geometry");
    let lib = EagleLibrary::open(write_lbr(&tmp.0));

    let r = lib.load("R0603").unwrap();
    let p1 = &r.pads[0];
    assert_eq!(p1.number, "1");
    assert_eq!(p1.kind, PadKind::Smd);
    assert_eq!(p1.shape, PadShape::Rect);
    // Eagle Y is up, the model Y is down.
    assert!(close(p1.pos, -0.8, -0.5), "{:?}", p1.pos);
    assert_eq!(p1.size, (nm(0.8), nm(0.9)));
    assert!(p1.layers.contains(LayerId::F_CU) && p1.layers.contains(LayerId::F_MASK) && p1.layers.contains(LayerId::F_PASTE));
    let p2 = &r.pads[1];
    assert!(matches!(p2.shape, PadShape::RoundRect { rratio } if (rratio - 0.25).abs() < 1e-9));
    assert!((p2.angle - 90.0).abs() < 1e-9);
    assert!(!p2.layers.contains(LayerId::F_PASTE), "cream=no leaves the paste opening out");

    let segs: Vec<_> = r.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))).collect();
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].layer, LayerId::F_SILKS);
    assert_eq!(segs[0].width, nm(0.127));
    if let GraphicGeom::Simple(Shape::Segment { a, b }) = &segs[0].geom {
        assert!(close(*a, -1.5, -1.0) && close(*b, 1.5, -1.0));
    }
    // The 90 degree wire from (1,0) to (0,1) is an arc about the origin through (r, r) / sqrt 2.
    let arc = r.graphics.iter().find_map(|g| match &g.geom {
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((*start, *mid, *end)),
        _ => None,
    });
    let (s, m, e) = arc.expect("arc");
    let h = std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(s, 1.0, 0.0) && close(e, 0.0, -1.0) && close(m, h, -h), "{s:?} {m:?} {e:?}");
    assert!(r.graphics.iter().any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. })) && g.layer == LayerId::F_FAB && g.filled));
    let circle = r.graphics.iter().find(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))).unwrap();
    assert!(circle.filled);
    if let GraphicGeom::Simple(Shape::Circle { radius, .. }) = circle.geom {
        assert_eq!(radius, nm(0.3));
    }
    assert_eq!(r.reference, "REF**");
    assert_eq!(r.value, "R0603");
    let texts = r.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Text { .. })).count();
    assert!(texts >= 2, "reference and value texts are read");

    let d = lib.load("DIP4").unwrap();
    assert_eq!(d.pads.len(), 4);
    let sq = &d.pads[0];
    assert_eq!(sq.kind, PadKind::ThruHole);
    assert_eq!(sq.shape, PadShape::Rect);
    assert_eq!(sq.size, (nm(1.6), nm(1.6)));
    assert_eq!(sq.drill.as_ref().unwrap().size, (nm(0.8), nm(0.8)));
    let long = &d.pads[1];
    assert_eq!(long.shape, PadShape::Oval);
    assert_eq!(long.size, (nm(3.2), nm(1.6)));
    assert!((long.angle - 90.0).abs() < 1e-9);
    let oct = &d.pads[2];
    assert!(matches!(oct.shape, PadShape::ChamferedRect { corners: 15, .. }));
    // No diameter in the file: drill 0.8 + 2 * 0.254.
    assert_eq!(oct.size.0, nm(0.8 + 2.0 * 0.254));
    let hole = &d.pads[3];
    assert_eq!(hole.kind, PadKind::NpThruHole);
    assert!(close(hole.pos, 7.62, -2.0));
    assert_eq!(hole.drill.as_ref().unwrap().size, (nm(1.2), nm(1.2)));
    assert!(d.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Poly(p) if p.len() == 3)));
}

#[test]
fn eagle_unsupported_items_recorded_in_loss_log() {
    let tmp = tmp_dir("loss");
    let lib = EagleLibrary::open(write_lbr(&tmp.0));

    let (fp, log) = lib.load_with_loss("LOSSY").unwrap();
    // The one supported pad and the plain wires survive.
    assert_eq!(fp.pads.len(), 1);
    let dropped: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::DroppedObject).map(|e| e.item.as_str()).collect();
    assert_eq!(dropped, vec!["dimension", "wire", "wire"]);
    let restrict = log.entries().iter().find(|e| e.reason.contains("tRestrict")).expect("restrict layer");
    assert_eq!(restrict.item, "wire");
    assert_eq!(restrict.location.file.as_deref(), Some("test.lbr"));
    assert!(restrict.location.line.is_some());
    assert_eq!(restrict.location.path.as_deref(), Some("LOSSY/wire"));
    assert!(log.entries().iter().any(|e| e.reason.contains("Mystery")));
    let approx: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::ApproximatedObject).map(|e| e.reason.as_str()).collect();
    assert_eq!(approx.len(), 2, "{approx:?}");
    assert!(approx.iter().any(|r| r.contains("longdash")));
    assert!(approx.iter().any(|r| r.contains("flattened")));
    // The log is per footprint: a package without losses has an empty one.
    assert!(lib.loss_log("R0603").unwrap().is_empty());
    assert_eq!(lib.loss_log("DIP4").unwrap().len(), 1, "only the derived pad diameter");
}

#[test]
fn eagle_malformed_input_is_an_error_not_a_panic() {
    assert!(parse_lbr("").is_err());
    assert!(parse_lbr("<eagle><drawing><library><packages><package name=\"A\"><wire x1=\"a\"").is_err());
    assert!(parse_lbr("<notEagle/>").is_err());
    assert!(parse_xml(&"<a>".repeat(200)).is_err());
    let tmp = tmp_dir("bad");
    let p = tmp.0.join("bad.lbr");
    std::fs::write(&p, "<eagle><drawing><library><packages><package name=\"A\"><smd x=\"1\"/></package></packages></library></drawing></eagle>").unwrap();
    let lib = EagleLibrary::open(&p);
    assert!(matches!(lib.list(), Err(LibError::Parse(_))));
    assert!(matches!(EagleLibrary::open(tmp.0.join("missing.lbr")).list(), Err(LibError::Io(_))));
    // An unbounded curve is refused instead of being flattened into billions of points.
    let wrap = |inner: &str| {
        format!("<eagle><drawing><library><packages><package name=\"A\">{inner}</package></packages></library></drawing></eagle>")
    };
    let poly = |curve: &str| {
        wrap(&format!(
            "<polygon width=\"0.1\" layer=\"21\"><vertex x=\"0\" y=\"0\" curve=\"{curve}\"/><vertex x=\"1\" y=\"0\"/><vertex x=\"1\" y=\"1\"/></polygon>"
        ))
    };
    assert!(matches!(parse_lbr(&poly("1e12")), Err(LibError::Parse(_))));
    assert!(matches!(parse_lbr(&poly("-361")), Err(LibError::Parse(_))));
    assert!(parse_lbr(&poly("360")).is_ok());
    let wire = wrap("<wire x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\" width=\"0.1\" layer=\"21\" curve=\"1e12\"/>");
    assert!(matches!(parse_lbr(&wire), Err(LibError::Parse(_))));
}

#[test]
fn eagle_text_mirror_flag_is_recorded_in_loss_log() {
    let tmp = tmp_dir("mirror");
    let p = tmp.0.join("m.lbr");
    std::fs::write(
        &p,
        "<eagle><drawing><layers><layer number=\"21\" name=\"tPlace\"/></layers><library><packages><package name=\"M\">\
         <text x=\"0\" y=\"0\" size=\"1\" layer=\"21\" rot=\"MR90\">HELLO</text>\
         </package></packages></library></drawing></eagle>",
    )
    .unwrap();
    let log = EagleLibrary::open(&p).loss_log("M").unwrap();
    let e: Vec<_> = log.entries().iter().filter(|e| e.item == "text" && e.reason.contains("mirror")).collect();
    assert_eq!(e.len(), 1, "{:?}", log.entries());
}
