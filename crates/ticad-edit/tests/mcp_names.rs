//! The MCP tools the registry generates keep the names and parameter shapes of the v0.2.0 tools,
//! so agents written against v0.2.0 keep working. The fixture is the v0.2.0 tool list, dumped at
//! tag v0.2.0 (see `crates/ticad-mcp/tests/fixtures/tools_v0_2_0.json`).

use serde_json::Value as J;
use std::collections::BTreeSet;
use ticad_edit::commands::registry;
use ticad_mcp::generated::{input_schema, tool_name};

/// v0.2.0 tools that are not registry commands. `exec` runs a tl script through ticad-dsl, which
/// depends on this crate, so no registry handler can run it; the MCP server serves it itself.
const SERVED_BY_SERVER: [&str; 1] = ["exec"];

fn fixture() -> J {
    serde_json::from_str(include_str!("../../ticad-mcp/tests/fixtures/tools_v0_2_0.json")).expect("fixture is JSON")
}

/// Whether the generated schema `reg` accepts every value of the v0.2.0 type `fix`. A length is a
/// JSON number in v0.2.0 and a number or an expression string in the registry, so the registry
/// may offer more types than the fixture names, never fewer.
fn accepts(reg: &J, fix: &J) -> bool {
    let fix_ty = fix["type"].as_str().expect("fixture type");
    let reg_types: Vec<&str> = match &reg["type"] {
        J::String(t) => vec![t.as_str()],
        J::Array(ts) => ts.iter().filter_map(J::as_str).collect(),
        _ => vec![],
    };
    if !reg_types.contains(&fix_ty) {
        return false;
    }
    fix_ty != "array" || accepts(&reg["items"], &fix["items"])
}

#[test]
fn registry_covers_every_v0_2_0_tool() {
    let reg = registry();
    let fixture = fixture();
    let tools = fixture["tools"].as_array().expect("fixture lists tools");
    assert_eq!(tools.len(), 40, "the v0.2.0 fixture lists 40 tools");
    let mut served = 0;
    for tool in tools {
        let name = tool["name"].as_str().expect("tool name");
        if SERVED_BY_SERVER.contains(&name) {
            served += 1;
            continue;
        }
        let mut specs = reg.iter().filter(|s| tool_name(s) == name);
        let spec = specs.next().unwrap_or_else(|| panic!("no registry command has MCP tool name {name}"));
        assert!(specs.next().is_none(), "{name}: more than one command has this MCP tool name");

        let schema = input_schema(spec);
        let props = schema["properties"].as_object().expect("properties");
        let required: BTreeSet<&str> = schema["required"].as_array().expect("required").iter().filter_map(J::as_str).collect();
        let want: BTreeSet<&str> = tool["parameters"].as_array().expect("parameters").iter().map(|p| p["name"].as_str().unwrap()).collect();
        for p in tool["parameters"].as_array().unwrap() {
            let pname = p["name"].as_str().unwrap();
            let prop = props.get(pname).unwrap_or_else(|| panic!("{name}: no parameter '{pname}'"));
            assert!(accepts(prop, p), "{name}.{pname}: registry type {prop} does not accept v0.2.0 type {p}");
            assert_eq!(required.contains(pname), p["required"].as_bool().unwrap(), "{name}.{pname}: required flag differs");
        }
        // Parameters the registry adds beyond v0.2.0 must be optional, so an agent that does not
        // know them can still make the v0.2.0 call.
        for extra in props.keys().filter(|k| !want.contains(k.as_str())) {
            assert!(!required.contains(extra.as_str()), "{name}.{extra}: an added parameter is required");
        }
    }
    assert_eq!(served, SERVED_BY_SERVER.len(), "every exempt tool is in the fixture");
}
