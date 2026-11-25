use std::collections::BTreeSet;
use std::sync::Arc;
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_mcp::TicadServer;

fn registry() -> Registry {
    let mut r = Registry::new();
    let mut s = CommandSpec::new("test.echo", "Echo");
    s.description = "Echo text back.".into();
    s.params = vec![
        ParamSpec::required("text", ParamType::Text),
        ParamSpec::optional("count", ParamType::Int, Value::Int(1)),
        ParamSpec::optional("width", ParamType::Length, Value::Length(250_000)).unit("mm"),
    ];
    r.register(s, Box::new(|_, p| Reply::text(format!("{}x{} w={}", p.str("text").unwrap(), p.int("count").unwrap(), p.length("width").unwrap())))).unwrap();
    let mut s = CommandSpec::new("test.named", "Named");
    s.description = "Has an explicit tool name.".into();
    s.mcp_name = Some("custom_tool".into());
    r.register(s, Box::new(|_, _| Reply::text("named"))).unwrap();
    let mut s = CommandSpec::new("test.rot", "Rotate");
    s.params = vec![ParamSpec::optional("angle", ParamType::Angle, Value::Angle(90.0))];
    r.register(s, Box::new(|_, _| Reply::text("rot"))).unwrap();
    r
}

fn server() -> TicadServer {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    TicadServer::new(e)
}

#[test]
fn every_registry_id_is_an_mcp_tool() {
    let reg = registry();
    let tools = server().tool_list();
    for spec in reg.iter() {
        let name = spec.mcp_name.clone().unwrap_or_else(|| spec.id.replace('.', "_"));
        let t = tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no tool {name}"));
        assert_eq!(t.description.as_deref(), Some(spec.description.as_str()));
        let props = t.input_schema["properties"].as_object().unwrap();
        let names: BTreeSet<&str> = props.keys().map(|k| k.as_str()).collect();
        let want: BTreeSet<&str> = spec.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, want, "{name}");
        let required: BTreeSet<&str> = t.input_schema["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let want_req: BTreeSet<&str> = spec.params.iter().filter(|p| p.is_required()).map(|p| p.name.as_str()).collect();
        assert_eq!(required, want_req, "{name}");
    }
    let echo = tools.iter().find(|t| t.name == "test_echo").unwrap();
    assert_eq!(echo.input_schema["properties"]["count"]["default"], 1);
    assert_eq!(echo.input_schema["properties"]["width"]["default"], 0.25);
    assert!(echo.input_schema["properties"]["width"]["description"].as_str().unwrap().contains("mm"));
    let rot = tools.iter().find(|t| t.name == "test_rot").unwrap();
    assert!(rot.input_schema["properties"]["angle"]["description"].as_str().unwrap().contains("deg"));
    assert!(tools.iter().any(|t| t.name == "custom_tool"));
}

#[test]
fn mcp_generated_call_invokes_command() {
    let s = server();
    let args = serde_json::json!({"text": "hi", "count": 3, "width": 0.5});
    let r = s.call_generated("test_echo", args.as_object()).expect("generated tool");
    assert_ne!(r.is_error, Some(true));
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains("hix3 w=500000"), "{json}");
    // Missing required parameter is a tool error naming it.
    let r = s.call_generated("test_echo", None).unwrap();
    assert_eq!(r.is_error, Some(true));
    assert!(serde_json::to_string(&r).unwrap().contains("text"));
    assert!(s.call_generated("no_such_tool", None).is_none());
}

#[test]
fn mcp_tool_names_unique() {
    let tools = server().tool_list();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    let set: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(names.len(), set.len());
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    // Without a registry nothing generated is listed.
    let plain = TicadServer::new(Engine::new()).tool_list();
    assert!(!plain.iter().any(|t| t.name == "test_echo"));
    // Deterministic across calls.
    assert_eq!(serde_json::to_string(&tools).unwrap(), serde_json::to_string(&server().tool_list()).unwrap());
}

#[test]
fn keep_params_publish_no_default_or_required() {
    let reg = ticad_edit::commands::registry();
    let schema = ticad_mcp::generated::input_schema(reg.get("place.move").unwrap());
    let props = schema["properties"].as_object().unwrap();
    for n in ["x", "y", "rotation"] {
        assert!(props[n].get("default").is_none(), "{n}: {}", props[n]);
    }
    let required: Vec<&str> = schema["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(required, ["reference"]);
}
