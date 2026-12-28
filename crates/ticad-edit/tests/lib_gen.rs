//! Tests for `lib.generators` and `lib.generate` (T3.096, ARCH_LIB_004).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::r#gen::{self, Generator, PadStyle, Param, ParamKind, ParamValue, Schema};
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::{Footprint, PadShape, Point};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A row of pads, `pins` long.
struct Row;

impl Generator for Row {
    fn id(&self) -> &str {
        "row"
    }
    fn description(&self) -> &str {
        "A row of pads"
    }
    fn params(&self) -> Schema {
        Schema::new()
            .with(Param::with_default("pins", ParamKind::Int, ParamValue::Int(2)).doc("Pad count."))
            .with(Param::with_default("pitch", ParamKind::Length, ParamValue::Length(2_000_000)))
            .with(Param::omittable("points", ParamKind::PointList))
    }
    fn generate(&self, p: &r#gen::Params) -> Result<Footprint, String> {
        let pins = p.int("pins").unwrap_or(0);
        let style = PadStyle::smd(PadShape::Rect, (1_000_000, 1_000_000));
        let numbers: Vec<String> = (1..=pins).map(|n| n.to_string()).collect();
        let name = p.text("points").map_or_else(|| format!("ROW{pins}"), |t| format!("POINTS {t}"));
        let mut fp = r#gen::new_footprint(&name)?;
        fp.pads = r#gen::pad_row(&style, Point::ZERO, Point::new(p.length("pitch").unwrap_or(0), 0), &numbers);
        Ok(fp)
    }
}

fn row_registry() -> Registry {
    let r = registry();
    r.generators().register(Arc::new(Row)).unwrap();
    r
}

/// A board copy in a temp dir, open, with the project library `Mine`.
fn project(tag: &str) -> (TempDir, Engine) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let dir = std::env::temp_dir().join(format!("ticad_lib_gen_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    std::fs::copy(src, dir.join("pic_programmer.kicad_pcb")).unwrap();
    let mut e = Engine::new();
    e.open(&dir.join("pic_programmer.kicad_pcb")).unwrap();
    let r = registry().invoke(&mut e, "lib.create", Params::new().text("path", "${KIPRJMOD}/Mine.pretty"));
    assert!(!r.is_error, "{}", r.text);
    (guard, e)
}

fn params(pairs: &[(&str, &str)]) -> Params {
    pairs.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))
}

#[test]
fn lib_generators_lists_each_schema() {
    let mut e = Engine::new();
    let none = registry().invoke(&mut e, "lib.generators", Params::new());
    assert!(!none.is_error && none.text == "no footprint generators", "{}", none.text);
    let r = row_registry().invoke(&mut e, "lib.generators", Params::new());
    assert_eq!(
        r.text,
        "row: A row of pads\n  pins (int, default 2): Pad count.\n  pitch (length, default 2mm)\n  points (list of points, optional)"
    );
}

#[test]
fn lib_generate_command_writes_the_named_library() {
    let (dir, mut e) = project("write");
    let lib = dir.0.join("Mine.pretty");
    let reg = row_registry();
    let mut run = |p: Params| -> Reply { reg.invoke(&mut e, "lib.generate", p) };

    let r = run(params(&[("id", "row"), ("params", "pins=3 pitch=50mil"), ("to", "Mine")]));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "generated footprint Mine:ROW3 (3 pads)");
    let fp = PrettyLibrary::open(&lib).load("ROW3").unwrap();
    assert_eq!(fp.pads.iter().map(|p| p.pos.x).collect::<Vec<_>>(), [-1_270_000, 0, 1_270_000]);

    let r = run(params(&[("id", "row"), ("to", "Mine:Pair")]));
    assert!(!r.is_error && lib.join("Pair.kicad_mod").is_file(), "{}", r.text);

    // an existing footprint is replaced only when asked
    let before = std::fs::read_to_string(lib.join("ROW3.kicad_mod")).unwrap();
    let p = params(&[("id", "row"), ("params", "pins=3"), ("to", "Mine")]);
    let r = run(p.clone());
    assert!(r.is_error && r.text.contains("exists") && r.text.contains("overwrite=true"), "{}", r.text);
    assert_eq!(std::fs::read_to_string(lib.join("ROW3.kicad_mod")).unwrap(), before);
    let r = run(p.with("overwrite", Value::Bool(true)));
    assert!(!r.is_error, "{}", r.text);
    assert_ne!(std::fs::read_to_string(lib.join("ROW3.kicad_mod")).unwrap(), before);

    // saved under another name, the value follows it
    assert_eq!(PrettyLibrary::open(&lib).load("Pair").unwrap().value, "Pair");

    // a list value holds spaces
    let r = run(params(&[("id", "row"), ("params", "points=0,0 1,1 pins=1")]));
    assert!(!r.is_error && r.text.starts_with("(footprint \"POINTS 0,0 1,1\""), "{}", r.text);

    // without to= the footprint text comes back and nothing is written
    let count = || std::fs::read_dir(&lib).unwrap().count();
    let files = count();
    let r = run(params(&[("id", "row"), ("params", "pins=4")]));
    assert!(!r.is_error && r.text.starts_with("(footprint \"ROW4\""), "{}", r.text);
    assert_eq!(count(), files);

    for (p, why) in [
        (params(&[("id", "nope")]), "unknown generator 'nope' (known: row)"),
        (params(&[("id", "row"), ("params", "pin=3")]), "unknown parameter 'pin'"),
        (params(&[("id", "row"), ("params", "pins=many")]), "expects int"),
        (params(&[("id", "row"), ("params", "pins=2 3")]), "'3' is not name=value"),
        (params(&[("id", "row"), ("params", "pins=2 pins=3")]), "given twice"),
        (params(&[("id", "row"), ("to", "Nowhere")]), "unknown library `Nowhere`"),
    ] {
        let r = run(p);
        assert!(r.is_error && r.text.contains(why), "{why}: {}", r.text);
    }
    assert_eq!(count(), files);
    assert_eq!(e.s().unwrap().history().len(), 0, "library files are not the board");
}

#[test]
fn lib_generate_parity_registry_tl_mcp() {
    let written = |dir: &TempDir| std::fs::read(dir.0.join("Mine.pretty/ROW3.kicad_mod")).unwrap();
    let command = params(&[("id", "row"), ("params", "pins=3 pitch=1.5mm"), ("to", "Mine")]);

    let (by_registry, mut e) = project("registry");
    let r = row_registry().invoke(&mut e, "lib.generate", command.clone());
    assert!(!r.is_error, "{}", r.text);

    let (by_tl, mut e) = project("tl");
    e.set_dispatch(Arc::new(row_registry()));
    let line = "lib.generate row pins=3 pitch=1.5mm to=Mine";
    let t = ticad_dsl::exec_line(&mut e, line).expect("a command");
    assert!(!t.reply.is_error, "{}", t.reply.text);
    assert_eq!(e.s().unwrap().history().len(), 0);

    let (by_mcp, mut e) = project("mcp");
    let reg = Arc::new(row_registry());
    e.set_dispatch(reg.clone());
    let handle = ticad_mcp::spawn_engine(e);
    let args = serde_json::json!({"id": "row", "params": "pins=3 pitch=1.5mm", "to": "Mine"});
    let result = ticad_mcp::generated::call(&reg, &handle, "lib_generate", args.as_object()).expect("an MCP tool");
    let v = serde_json::to_value(&result).unwrap();
    assert_ne!(v["isError"], true, "{v}");
    let _ = handle.close_clean();

    assert_eq!(written(&by_registry), written(&by_tl));
    assert_eq!(written(&by_registry), written(&by_mcp));
}

// Infrastructure test, no requirement (T3.154: the words a form saves with read back as the
// values it previewed, or are refused).
#[test]
fn params_text_reads_back_as_the_values_or_names_the_one_it_cannot_carry() {
    use ticad_edit::commands::lib_gen::{bind_values, params_text};
    use ticad_edit::units::DisplayUnits;
    let units = DisplayUnits::default();
    let schema = Schema::new()
        .with(Param::with_default("label", ParamKind::Text, ParamValue::Text("x".into())))
        .with(Param::with_default("pitch", ParamKind::Length, ParamValue::Length(2_000_000)))
        .with(Param::with_default("tilt", ParamKind::Angle, ParamValue::Angle(0.0)))
        .with(Param::with_default("scale", ParamKind::Num, ParamValue::Num(1.0)))
        .with(Param::with_default("thermal", ParamKind::Bool, ParamValue::Bool(true)));
    let given = params(&[("label", "two words"), ("pitch", "100mil"), ("tilt", "30"), ("scale", "1/3"), ("thermal", "false")]);
    let values = bind_values("lib.generate", &schema, &given, &units).unwrap();
    assert_eq!(values.length("pitch"), Some(2_540_000));
    let text = params_text(&schema, &values, &units).unwrap();
    assert!(text.starts_with("label=two words pitch=2.54mm tilt=30deg"), "{text}");

    // Values that were not set stay out, and an emptied text is still carried.
    let label = |t: &str| r#gen::Params::new().with("label", ParamValue::Text(t.into()));
    assert_eq!(params_text(&schema, &label("V=5"), &units).unwrap(), "label=V=5");
    assert_eq!(params_text(&schema, &label(""), &units).unwrap(), "label=");
    for lost in ["a b=c", "two  spaces", "led "] {
        assert_eq!(params_text(&schema, &label(lost), &units), Err("label".to_owned()), "{lost:?}");
    }
}
