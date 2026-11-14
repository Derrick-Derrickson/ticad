use std::collections::BTreeMap;
use ticad_model::ext::{self, Value};
use ticad_sexpr::{parse, prettify, to_compact, FormatMode};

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

// req: none (infrastructure, T1.015)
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
    ext::set_value(&mut node, "cfg", &v);
    assert_eq!(ext::get_value(&node, "cfg"), Some(v));
    assert_eq!(ext::get(&node, "missing"), None);
}

// req: none (infrastructure, T1.015)
#[test]
fn ext_set_is_idempotent_and_ordered() {
    let mut node = parse("(kicad_pcb (property \"other\" \"x\") (net 0 \"\"))").unwrap();
    ext::set(&mut node, "b", "2");
    ext::set(&mut node, "a", "1");
    let once = to_compact(&node);
    ext::set(&mut node, "a", "1");
    ext::set(&mut node, "b", "2");
    assert_eq!(to_compact(&node), once);
    assert_eq!(
        once,
        "(kicad_pcb (property \"other\" \"x\") (property \"ticad:a\" \"1\") (property \"ticad:b\" \"2\") (net 0 \"\"))"
    );
    ext::set(&mut node, "a", "9");
    assert_eq!(ext::get(&node, "a").as_deref(), Some("9"));
    assert_eq!(ext::keys(&node), vec!["a".to_string(), "b".to_string()]);
    assert!(ext::remove(&mut node, "a"));
    assert_eq!(ext::get(&node, "a"), None);
}

// req: none (infrastructure, T1.015)
#[test]
fn ext_properties_survive_sexpr_prettify() {
    let mut node = parse("(kicad_pcb (version 20240108) (net 0 \"\"))").unwrap();
    ext::set_value(&mut node, "cfg", &structured());
    ext::set(&mut node, "plain", "hello");
    let pretty = prettify(&to_compact(&node), FormatMode::Normal);
    let back = parse(&pretty).unwrap();
    assert_eq!(ext::get_value(&back, "cfg"), Some(structured()));
    assert_eq!(ext::get(&back, "plain").as_deref(), Some("hello"));
    assert_eq!(prettify(&to_compact(&back), FormatMode::Normal), pretty);
}
