use std::sync::Arc;
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

fn echo_spec(id: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, "Echo");
    s.aliases = vec!["ec".into()];
    s.params = vec![
        ParamSpec::required("text", ParamType::Text),
        ParamSpec::optional("count", ParamType::Int, Value::Int(1)),
        ParamSpec::optional("width", ParamType::Length, Value::Length(250_000)).unit("mm"),
    ];
    s
}

fn registry() -> Registry {
    let mut r = Registry::new();
    r.register(
        echo_spec("test.echo"),
        Box::new(|_, p| Reply::text(format!("{}x{} w={}", p.str("text").unwrap(), p.int("count").unwrap(), p.length("width").unwrap()))),
    )
    .unwrap();
    r
}

// req: REQ_UI_236
#[test]
fn req_ui_236_stable_ids_invoke_commands() {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    let r = e.invoke("test.echo", Params::new().text("text", "hi"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "hix1 w=250000");
    let r = e.invoke("ec", Params::new().text("text", "yo").text("count", "3").text("width", "0.5"));
    assert_eq!(r.text, "yox3 w=500000");
    let r = e.invoke("test.ecoh", Params::new());
    assert!(r.is_error);
    assert!(r.text.contains("test.echo"), "{}", r.text);
    // sorted listing and spec lookup by alias
    let reg = registry();
    assert_eq!(reg.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["test.echo"]);
    assert_eq!(reg.get("ec").unwrap().id, "test.echo");
    assert!(reg.enabled("test.echo", &e).is_ok());
}

#[test]
fn registry_rejects_duplicate_id() {
    let mut r = registry();
    let h = || Box::new(|_: &mut Engine, _: &Params| Reply::text("")) as ticad_edit::Handler;
    assert!(r.register(echo_spec("test.echo"), h()).unwrap_err().contains("duplicate"));
    // an alias colliding with an existing ID or alias is also refused
    let mut s = CommandSpec::new("test.other", "Other");
    s.aliases = vec!["ec".into()];
    assert!(r.register(s, h()).is_err());
    assert!(r.register(CommandSpec::new("noaction", "Bad"), h()).is_err());
    assert_eq!(r.iter().count(), 1);
}

#[test]
fn params_typed_defaults_and_errors() {
    let reg = registry();
    let mut e = Engine::new();
    let missing = reg.invoke(&mut e, "test.echo", Params::new());
    assert!(missing.is_error && missing.text.contains("missing required parameter 'text'"), "{}", missing.text);
    let wrong = reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").text("count", "many"));
    assert!(wrong.is_error && wrong.text.contains("'count' expects int"), "{}", wrong.text);
    let wrong = reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").with("count", Value::Bool(true)));
    assert!(wrong.is_error && wrong.text.contains("expects int"), "{}", wrong.text);
    let unknown = reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").text("colour", "red"));
    assert!(unknown.is_error && unknown.text.contains("unknown parameter 'colour'"), "{}", unknown.text);
    let bad_len = reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").text("width", "1,5"));
    assert!(bad_len.is_error && bad_len.text.contains("expects length"), "{}", bad_len.text);
}

// req: REQ_UI_067
#[test]
fn req_ui_067_registry_length_accepts_expressions() {
    let reg = registry();
    let mut e = Engine::new();
    let mut w = |t: &str| reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").text("width", t));
    assert!(w("1+2*3").text.ends_with("w=7000000"));
    assert!(w("10mil+0.1mm").text.ends_with("w=354000"));
    assert!(w("(2+3)/2").text.ends_with("w=2500000"));
    // relative forms are rejected: the default is not the edited object's current value
    for t in ["+0.5", "*2"] {
        let r = w(t);
        assert!(r.is_error && r.text.contains("relative forms"), "{}", r.text);
    }
    let specs = [
        ParamSpec::required("scale", ParamType::Num),
        ParamSpec::optional("turn", ParamType::Angle, Value::Angle(10.0)),
    ];
    let bind = |name: &str, t: &str| ticad_edit::params::bind("t", &specs, &Params::new().text("scale", "1").text(name, t), &ticad_edit::units::DisplayUnits::default());
    assert_eq!(bind("scale", "(1+2)/2").unwrap().num("scale"), Some(1.5));
    assert_eq!(bind("scale", "0.1+0.2").unwrap().num("scale"), Some(0.3));
    assert!(bind("scale", "1e3").is_err() && bind("scale", "inf").is_err() && bind("scale", "NaN").is_err());
    assert!(bind("scale", "2mm").is_err());
    assert_eq!(bind("turn", "90*2deg").unwrap().num("turn"), Some(180.0));
    assert_eq!(bind("turn", "(45+45)/2").unwrap().num("turn"), Some(45.0));
    // relative forms are rejected on Angle too, with or without a default
    assert!(bind("turn", "*2").is_err() && bind("turn", "+45").is_err());
    assert!(bind("scale", "*2").is_err());
    let bad = w("2mm*3mm");
    assert!(bad.is_error && bad.text.contains("expects length") && bad.text.contains("column 4"), "{}", bad.text);
    // Int and Num parameters take dimensionless expressions too
    let mut c = |t: &str| reg.invoke(&mut e, "test.echo", Params::new().text("text", "a").text("count", t));
    assert!(c("2*3").text.contains("x6 "), "{}", c("2*3").text);
    assert!(c("(1+3)/2").text.contains("x2 "));
    assert!(c("7/2").is_error);
    assert!(c("2mm").is_error);
}
