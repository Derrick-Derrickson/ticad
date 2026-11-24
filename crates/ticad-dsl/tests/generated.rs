use std::sync::Arc;
use ticad_dsl::exec_line;
use ticad_dsl::generated::{format_line, parse_line};
use ticad_edit::params::bind;
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

fn registry() -> Registry {
    let mut r = Registry::new();
    let h = || Box::new(|_: &mut Engine, p: &Params| Reply::text(format!("{:?}", p.0))) as ticad_edit::Handler;
    let mut echo = CommandSpec::new("test.echo", "Echo");
    echo.aliases = vec!["ec".into()];
    echo.example = Some("test.echo \"hello world\" count=2 width=0.5".into());
    echo.params = vec![
        ParamSpec::required("text", ParamType::Text),
        ParamSpec::optional("count", ParamType::Int, Value::Int(1)),
        ParamSpec::optional("width", ParamType::Length, Value::Length(250_000)).unit("mm"),
    ];
    r.register(echo, h()).unwrap();
    let mut mv = CommandSpec::new("part.move", "Move");
    mv.example = Some("part.move U1 12.5 -3 angle=90".into());
    mv.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        ParamSpec::required("x", ParamType::Num),
        ParamSpec::required("y", ParamType::Num),
        ParamSpec::optional("angle", ParamType::Angle, Value::Angle(0.0)).unit("deg"),
        ParamSpec::optional("lock", ParamType::Bool, Value::Bool(false)),
    ];
    r.register(mv, h()).unwrap();
    let mut path = CommandSpec::new("file.open", "Open");
    path.example = Some("file.open \"my dir/a#b=c.kicad_pcb\"".into());
    path.params = vec![ParamSpec::required("path", ParamType::Text)];
    r.register(path, h()).unwrap();
    let mut exp = CommandSpec::new("file.export", "Export");
    exp.example = Some("file.export path=\"my dir/a#b=c.gbr\" layer=B.Cu".into());
    exp.params = vec![ParamSpec::optional("layer", ParamType::Text, Value::Text("F.Cu".into())), ParamSpec::required("path", ParamType::Text)];
    r.register(exp, h()).unwrap();
    let mut bare = CommandSpec::new("edit.undo", "Undo");
    bare.example = Some("edit.undo".into());
    r.register(bare, h()).unwrap();
    r
}

fn typed(reg: &Registry, id: &str, p: &Params) -> Params {
    bind(id, &reg.get(id).unwrap().params, p, &ticad_edit::units::DisplayUnits::default()).unwrap()
}

#[test]
fn every_registry_id_is_a_tl_command() {
    let reg = registry();
    for spec in reg.iter() {
        let ex = spec.example.as_deref().unwrap_or_else(|| panic!("{} has no example", spec.id));
        let (id, params) = parse_line(&reg, ex).unwrap().unwrap_or_else(|| panic!("{} not a tl command", spec.id));
        assert_eq!(id, spec.id);
        let line = format_line(&reg, &id, &typed(&reg, &id, &params)).unwrap();
        let (id2, params2) = parse_line(&reg, &line).unwrap().unwrap();
        assert_eq!(id2, id, "{line}");
        assert_eq!(typed(&reg, &id2, &params2), typed(&reg, &id, &params), "{line}");
    }
    // Running through exec_line reaches the handler, including by alias and with a quoted '#'.
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    let r = exec_line(&mut e, "file.open \"a#b.kicad_pcb\" # comment").unwrap();
    assert!(!r.reply.is_error, "{}", r.reply.text);
    assert!(r.reply.text.contains("a#b.kicad_pcb"), "{}", r.reply.text);
    assert!(!exec_line(&mut e, "ec hi").unwrap().reply.is_error);
    // Unknown words still fail as before.
    assert!(exec_line(&mut e, "frobnicate 1").unwrap().reply.text.contains("unknown command"));
}

#[test]
fn tl_positional_and_named_forms_equal() {
    let reg = registry();
    let a = parse_line(&reg, "part.move U1 12.5 -3 angle=90").unwrap().unwrap();
    let b = parse_line(&reg, "part.move ref=U1 y=-3 x=12.5 angle=90").unwrap().unwrap();
    let c = parse_line(&reg, "part.move U1 12.5 -3 90").unwrap().unwrap();
    assert_eq!(a, b);
    assert_eq!(a, c);
    let r = parse_line(&reg, "part.move ref=\"U 1\" 1 2");
    assert!(r.is_err(), "positional after name=value");
    let u = parse_line(&reg, "part.move \"U 1\" 1 2").unwrap().unwrap();
    let n = parse_line(&reg, "part.move y=2 ref=\"U 1\" x=1").unwrap().unwrap();
    assert_eq!(u, n);
    // a quoted value containing '=' is a value, not a name=value pair
    let q = parse_line(&reg, "ec \"a=b\"").unwrap().unwrap();
    assert_eq!(q.1.str("text"), Some("a=b"));
    assert_eq!(format_line(&reg, "ec", &q.1).unwrap(), "test.echo \"a=b\"");
}

#[test]
fn tl_named_quoted_value_round_trips() {
    let reg = registry();
    let mut p = Params::new();
    p = p.text("path", "my dir/a#b=c.gbr");
    let line = format_line(&reg, "file.export", &p).unwrap();
    assert_eq!(line, "file.export path=\"my dir/a#b=c.gbr\"");
    let (_, back) = parse_line(&reg, &line).unwrap().unwrap();
    assert_eq!(back, p);
    let (_, both) = parse_line(&reg, "file.export path=\"my dir/a.gbr\" layer=B.Cu").unwrap().unwrap();
    assert_eq!(both.str("layer"), Some("B.Cu"));
    assert_eq!(both.str("path"), Some("my dir/a.gbr"));
}

#[test]
fn short_form_comment_strip_unchanged() {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    // an odd quote before '#' in a short form still has its comment stripped
    let r = exec_line(&mut e, "?u 5\" # note");
    assert_eq!(r.unwrap().line, "?u 5\"");
}

#[test]
fn tl_unknown_parameter_reports_command_usage() {
    let reg = registry();
    let err = parse_line(&reg, "test.echo hi colour=red").unwrap_err();
    assert!(err.contains("unknown parameter 'colour'"), "{err}");
    assert!(err.contains("test.echo <text:text> [count:int=1] [width:length(mm)=0.25]"), "{err}");
    let err = parse_line(&reg, "edit.undo 1").unwrap_err();
    assert!(err.contains("too many values"), "{err}");
    assert!(parse_line(&reg, "nothing here").unwrap().is_none());
}

#[test]
fn full_registry_examples_round_trip_through_tl() {
    let reg = ticad_edit::commands::registry();
    for spec in reg.iter() {
        let ex = spec.example.as_deref().unwrap_or_else(|| panic!("{} has no example", spec.id));
        let (id, params) = parse_line(&reg, ex).unwrap().unwrap_or_else(|| panic!("{} not a tl command", spec.id));
        assert_eq!(id, spec.id);
        let line = format_line(&reg, &id, &typed(&reg, &id, &params)).unwrap();
        let (id2, params2) = parse_line(&reg, &line).unwrap().unwrap();
        assert_eq!(id2, id, "{line}");
        assert_eq!(typed(&reg, &id2, &params2), typed(&reg, &id, &params), "{line}");
    }
}

#[test]
fn keep_params_show_no_default_in_usage() {
    let reg = ticad_edit::commands::registry();
    let u = ticad_dsl::generated::usage(reg.get("place.move").unwrap());
    assert!(u.contains("[x:length(mm)]") && u.contains("[rotation:angle(deg)]"), "{u}");
    assert!(!u.contains("NaN") && !u.contains("9223372036854"), "{u}");
}
