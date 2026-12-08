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

/// v0.2.0 defaults that the registry deliberately does not publish in its schema, as
/// `mcp_tool.param`. Each is an `optional_keep` parameter, because an absent argument must leave the
/// setting alone (or, for the view, select the same default the handler already applies):
/// - `route.options` changes only the settings it is given. Its absent values are the engine's
///   current route-image state, which starts at the v0.2.0 values for `images`, `image_tokens`,
///   `image_size` and `terse_px` (`RouteImage::default`). `terse` starts false in the engine, but
///   the MCP server sets it to true at startup (v0.2.0 and today), so the fixture value is right
///   for MCP sessions.
/// - `view`: an absent `tokens` reaches `unwrap_or(1024)` in ticad-render's `view.rs`.
const UNPUBLISHED_DEFAULTS: [&str; 6] = [
    "route_options.images",
    "route_options.image_tokens",
    "route_options.image_size",
    "route_options.terse",
    "route_options.terse_px",
    "view.tokens",
];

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
    let mut unpublished: BTreeSet<String> = BTreeSet::new();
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
            // Relaxing a v0.2.0 parameter from required to optional is backward compatible (every
            // old call still works), whereas making an optional parameter required breaks callers.
            assert!(
                !required.contains(pname) || p["required"].as_bool().unwrap(),
                "{name}.{pname}: v0.2.0 optional parameter became required"
            );
            if let Some(want_default) = p.get("default") {
                match prop.get("default") {
                    Some(got) => {
                        assert_eq!(got, want_default, "{name}.{pname}: default differs from v0.2.0");
                    }
                    None => {
                        let key = format!("{name}.{pname}");
                        assert!(UNPUBLISHED_DEFAULTS.contains(&key.as_str()), "{key}: v0.2.0 default {want_default} is not published by the registry");
                        unpublished.insert(key);
                    }
                }
            }
        }
        // Parameters the registry adds beyond v0.2.0 must be optional, so an agent that does not
        // know them can still make the v0.2.0 call.
        for extra in props.keys().filter(|k| !want.contains(k.as_str())) {
            assert!(!required.contains(extra.as_str()), "{name}.{extra}: an added parameter is required");
        }
    }
    assert_eq!(served, SERVED_BY_SERVER.len(), "every exempt tool is in the fixture");
    let expected: BTreeSet<String> = UNPUBLISHED_DEFAULTS.iter().map(|s| s.to_string()).collect();
    assert_eq!(unpublished, expected, "every exception in UNPUBLISHED_DEFAULTS is still a v0.2.0 default the registry does not publish");
}
