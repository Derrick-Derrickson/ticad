//! The front ends name themselves to the usage counts (T5.011, REQ_UI_275).

use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use ticad_agent::model::{Event, Model, Scripted, Usage};
use ticad_agent::{Agent, AgentConfig};
use ticad_edit::prefs::{PrefValue, SettingDef};
use ticad_edit::{Registry, UsageHandle};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;

/// One turn that calls the `prefs_get` tool, then an end of turn.
struct ToolCall {
    called: bool,
}

impl Model for ToolCall {
    fn stream(&mut self, _body: &Value, on: &mut dyn FnMut(Event) -> bool) -> Result<Usage, String> {
        if !self.called {
            self.called = true;
            on(Event::BlockStart { index: 0, block: json!({"type": "tool_use", "id": "1", "name": "prefs_get", "input": {}}) });
            on(Event::InputJsonDelta { index: 0, json: r#"{"path":"usage.send"}"#.into() });
            on(Event::BlockStop { index: 0 });
            on(Event::Stop { reason: "tool_use".into() });
        } else {
            on(Event::Stop { reason: "end_turn".into() });
        }
        Ok(Usage::default())
    }
}

/// An opted-in registry that keeps its records in memory, and an engine dispatching to it.
fn opted_in() -> (Arc<Registry>, Engine) {
    let reg = ticad_edit::commands::registry();
    reg.prefs()
        .register_schema(|s| {
            if s.get("usage.send").is_none() {
                s.register(SettingDef::new(
                    "usage.send",
                    "Data Collection",
                    "Send usage data",
                    "Send anonymous usage data.",
                    PrefValue::Bool(false),
                ))
                .unwrap();
            }
        })
        .unwrap();
    reg.prefs().set("usage.send", PrefValue::Bool(true)).unwrap();
    let reg = Arc::new(reg);
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb")).unwrap();
    (reg, e)
}

/// The origins counted for `prefs.get` since the last call, one per count.
fn take(usage: UsageHandle) -> Vec<String> {
    let origins = usage
        .records()
        .into_iter()
        .flat_map(|r| r.counts)
        .filter(|c| c.command == "prefs.get")
        .flat_map(|c| std::iter::repeat_n(c.origin, c.count as usize))
        .collect();
    usage.clear().unwrap();
    origins
}

const LINE: &str = "prefs.get path=usage.send";

#[test]
fn usage_each_front_end_names_its_origin() {
    let (reg, mut e) = opted_in();
    let args = json!({"path": "usage.send"});

    ticad_dsl::exec_script(&mut e, LINE, false);
    assert_eq!(take(reg.usage()), ["tl"]);

    ticad_mcp::generated::call_engine(&reg, &mut e, "prefs_get", args.as_object()).unwrap();
    assert_eq!(take(reg.usage()), ["mcp"]);

    let model = Scripted { turns: vec![format!("{LINE}\n"), "done\n".into()], requests: vec![] };
    let cfg = AgentConfig { verbose: false, ..Default::default() };
    let mut agent = Agent::new(model, cfg.clone(), &e, "read a setting");
    agent.run(&mut e, &mut |_| {});
    assert_eq!(take(reg.usage()), ["agent"]);

    ticad_agent::toolagent::run(&mut ToolCall { called: false }, &cfg, &mut e, "read a setting", &mut |_| {});
    assert_eq!(take(reg.usage()), ["agent"]);

    let handle = EngineHandle::spawn(e);
    let mut h: &EngineHandle = &handle;
    ticad_dsl::exec_script(&mut h, LINE, false);
    assert_eq!(take(reg.usage()), ["tl"]);

    ticad_mcp::generated::call(&reg, &handle, "prefs_get", args.as_object()).unwrap();
    assert_eq!(take(reg.usage()), ["mcp"]);
}
