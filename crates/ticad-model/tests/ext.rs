use std::collections::BTreeMap;
use ticad_model::ext::{self, Value};
use ticad_sexpr::{parse, prettify, to_compact, FormatMode, Sexpr};

fn structured() -> Value {
    let mut m = BTreeMap::new();
    m.insert("width".to_string(), Value::Length(250_000));
    m.insert("name".to_string(), Value::Str("a \"q\" \\ b".into()));
    m.insert("on".to_string(), Value::Bool(true));
    m.insert("n".to_string(), Value::Int(-3));
    m.insert(
        "pts".to_string(),
        Value::List(vec![Value::Length(-1), Value::Length(1_000_000), Value::Map(BTreeMap::new())]),
    );
    Value::Map(m)
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_round_trip_structured_value() {
    let v = structured();
    let text = v.encode();
    assert_eq!(
        text,
        r#"{"n":-3,"name":"a \"q\" \\ b","on":true,"pts":[-1nm,1000000nm,{}],"width":250000nm}"#
    );
    assert_eq!(Value::decode(&text), Some(v.clone()));
    let mut node = parse("(footprint \"R\" (layer \"F.Cu\"))").unwrap();
    ext::set_value(&mut node, "cfg", &v).unwrap();
    assert_eq!(ext::get_value(&node, "cfg"), Some(v));
    assert_eq!(ext::get(&node, "missing"), None);
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_set_is_idempotent_and_ordered() {
    let mut node = parse("(kicad_pcb (property \"other\" \"x\") (net 0 \"\"))").unwrap();
    ext::set(&mut node, "b", "2").unwrap();
    ext::set(&mut node, "a", "1").unwrap();
    let once = to_compact(&node);
    ext::set(&mut node, "a", "1").unwrap();
    ext::set(&mut node, "b", "2").unwrap();
    assert_eq!(to_compact(&node), once);
    assert_eq!(
        once,
        "(kicad_pcb (property \"other\" \"x\") (property \"ticad:a\" \"1\") (property \"ticad:b\" \"2\") (net 0 \"\"))"
    );
    ext::set(&mut node, "a", "9").unwrap();
    assert_eq!(ext::get(&node, "a").as_deref(), Some("9"));
    assert_eq!(ext::keys(&node), vec!["a".to_string(), "b".to_string()]);
    assert!(ext::remove(&mut node, "a"));
    assert_eq!(ext::get(&node, "a"), None);
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_properties_survive_sexpr_prettify() {
    let mut node = parse("(kicad_pcb (version 20240108) (net 0 \"\"))").unwrap();
    ext::set_value(&mut node, "cfg", &structured()).unwrap();
    ext::set(&mut node, "plain", "hello").unwrap();
    let pretty = prettify(&to_compact(&node), FormatMode::Normal);
    let back = parse(&pretty).unwrap();
    assert_eq!(ext::get_value(&back, "cfg"), Some(structured()));
    assert_eq!(ext::get(&back, "plain").as_deref(), Some("hello"));
    assert_eq!(prettify(&to_compact(&back), FormatMode::Normal), pretty);
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_set_refuses_unsupported_nodes() {
    for src in ["(segment (start 0 0) (end 1 1))", "(gr_line (layer \"F.Cu\"))", "(zone (net 1))"] {
        let mut n = parse(src).unwrap();
        assert!(matches!(ext::set(&mut n, "k", "v"), Err(ext::ExtError::Unsupported(_))), "{src}");
        assert_eq!(to_compact(&n), src);
    }
    let mut atom = Sexpr::atom("x");
    assert_eq!(ext::set(&mut atom, "k", "v"), Err(ext::ExtError::NotAList));
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_footprint_property_hidden_and_value_only_update() {
    let mut fp = parse("(footprint \"R\" (layer \"F.Cu\"))").unwrap();
    ext::set(&mut fp, "a", "1").unwrap();
    assert_eq!(to_compact(&fp), "(footprint \"R\" (layer \"F.Cu\") (property \"ticad:a\" \"1\" (hide yes)))");
    let mut saved = parse(
        "(footprint \"R\" (property \"ticad:a\" \"1\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"u\")))",
    )
    .unwrap();
    let before = to_compact(&saved);
    ext::set(&mut saved, "a", "1").unwrap();
    assert_eq!(to_compact(&saved), before);
    ext::set(&mut saved, "a", "2").unwrap();
    assert_eq!(to_compact(&saved), before.replace("\"1\"", "\"2\""));
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_decode_rejects_non_canonical() {
    for bad in [
        "+3", "007", "-0", "03", "+5nm", "05nm", "-0nm", "{\"b\":1,\"a\":2}", "{\"a\":1,\"a\":2}", "1 ", " 1", "1,2", "true false",
        "[1, 2]", "\"a\"x", "", "[1,]",
    ] {
        assert_eq!(Value::decode(bad), None, "{bad:?}");
    }
    for good in ["3", "-3", "0", "0nm", "-5nm", "{\"a\":1,\"b\":2}", "[]", "{}"] {
        let v = Value::decode(good).expect(good);
        assert_eq!(v.encode(), good);
    }
    let deep = "[".repeat(100_000);
    assert_eq!(Value::decode(&deep), None);
    let ok = format!("{}{}", "[".repeat(ext::MAX_DEPTH), "]".repeat(ext::MAX_DEPTH));
    assert!(Value::decode(&ok).is_some());
}

fn kicad_cli(args: &[&std::ffi::OsStr]) -> std::process::Output {
    std::process::Command::new("kicad-cli").args(args).output().unwrap()
}

// infrastructure, no requirement (T1.015)
#[test]
fn ext_kicad_opens_saves_and_hides_properties() {
    use std::ffi::OsStr;
    if std::process::Command::new("kicad-cli").arg("--version").output().is_err() {
        eprintln!("kicad-cli not found; skipping");
        return;
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let Ok(text) = std::fs::read_to_string(&src) else {
        eprintln!("corpus board missing; skipping");
        return;
    };
    let mut board = parse(&text).unwrap();
    ext::set(&mut board, "board", "bv").unwrap();
    let items = board.as_list_mut().unwrap();
    let fpi = items.iter().position(|c| c.is("footprint")).unwrap();
    ext::set_value(&mut items[fpi], "cfg", &structured()).unwrap();
    ext::set(&mut items[fpi], "plain", "SECRETTEXT").unwrap();

    let dir = std::env::temp_dir().join(format!("ticad-ext-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("t.kicad_pcb");
    std::fs::write(&pcb, prettify(&to_compact(&board), FormatMode::Normal)).unwrap();

    // KiCad loads it and re-saves it.
    let up = kicad_cli(&[OsStr::new("pcb"), OsStr::new("upgrade"), OsStr::new("--force"), pcb.as_os_str()]);
    assert!(up.status.success(), "{}{}", String::from_utf8_lossy(&up.stdout), String::from_utf8_lossy(&up.stderr));
    let saved = parse(&std::fs::read_to_string(&pcb).unwrap()).unwrap();
    assert_eq!(ext::get(&saved, "board").as_deref(), Some("bv"));
    let fp = saved.children("footprint").next().unwrap();
    assert_eq!(ext::get_value(fp, "cfg"), Some(structured()));
    for c in fp.args().iter().filter(|c| c.is("property") && c.arg(0).and_then(Sexpr::as_str).is_some_and(|k| k.starts_with("ticad:"))) {
        assert!(c.child("hide").is_some() || c.has_flag("hide"), "property not hidden after KiCad save: {}", to_compact(c));
    }

    // Hidden properties are absent from the plot.
    let svg = dir.join("out.svg");
    let ex = kicad_cli(&[
        OsStr::new("pcb"), OsStr::new("export"), OsStr::new("svg"), OsStr::new("--layers"), OsStr::new("F.Fab"),
        OsStr::new("--output"), svg.as_os_str(), pcb.as_os_str(),
    ]);
    assert!(ex.status.success(), "{}", String::from_utf8_lossy(&ex.stderr));
    let plot = std::fs::read_to_string(&svg).unwrap();
    assert!(!plot.contains("SECRETTEXT"));
    std::fs::remove_dir_all(&dir).ok();
}
