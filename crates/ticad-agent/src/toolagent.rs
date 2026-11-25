//! Baseline harness: the same engine exposed as ordinary JSON tool calls (one action per call).
//! Used by `ticad bench` to measure what the streaming tl harness saves. The tools are the
//! generated MCP list of the command registry, so every command is a tool and the deny list
//! names command IDs.

use crate::model::{Event, Model};
use crate::{AgentConfig, RunStats};
use serde_json::{json, Value};
use std::sync::Arc;
use ticad_edit::Registry;
use ticad_engine::command::Dispatch;
use ticad_engine::Engine;

pub const SYSTEM: &str = "You are laying out a printed circuit board in ticad using tools. Coordinates are mm, +x right, +y DOWN. Layers F.Cu/B.Cu/In1.Cu or L1..Ln. Route one connection at a time: route_begin at a pad, route_to points (each checked against clearance rules; a rejection names the blocker and the furthest legal point), route_via to change layers, route_to with a pad to finish, then route_commit. Use net/footprint for exact pad positions and view (choose a vision-token budget) to look. drc checks the design rules, zones_fill refills copper zones (do this after routing, before drc), rip_net rips up a net. Stop calling tools when the goal is met.";

/// The registry the engine dispatches to; the standard one is installed when none is set.
fn dispatch(e: &mut Engine) -> Option<Arc<dyn Dispatch>> {
    if e.dispatcher().is_none() {
        e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    }
    e.dispatcher()
}

/// Whether the tool `name` is a command the session refused (its ID is in `deny`).
fn denied(reg: &Registry, deny: &[String], name: &str) -> bool {
    reg.iter().any(|s| ticad_mcp::generated::tool_name(s) == name && deny.contains(&s.id))
}

/// One tool per registry command, from the generated MCP list, minus the denied command IDs.
pub fn tools(reg: &Registry, deny: &[String]) -> Vec<Value> {
    ticad_mcp::generated::tools(reg)
        .iter()
        .filter(|t| !denied(reg, deny, &t.name))
        .map(|t| {
            let v = serde_json::to_value(t).unwrap_or(Value::Null);
            json!({"name": v["name"], "description": v["description"], "input_schema": v["inputSchema"]})
        })
        .collect()
}

/// Run tool `name` through the registry. Returns the reply as tool-result content (text and
/// images) and whether it failed.
fn call(e: &mut Engine, reg: &Registry, deny: &[String], name: &str, a: &Value) -> (Vec<Value>, bool) {
    e.route_image.enabled = false;
    if denied(reg, deny, name) {
        return (vec![json!({"type": "text", "text": format!("'{name}' is not available in this session")})], true);
    }
    let Some(res) = ticad_mcp::generated::call(reg, e, name, a.as_object()) else {
        return (vec![json!({"type": "text", "text": format!("unknown tool {name}")})], true);
    };
    let v = serde_json::to_value(&res).unwrap_or(Value::Null);
    let content = v["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| match c["type"].as_str() {
                    Some("text") => Some(json!({"type": "text", "text": c["text"]})),
                    Some("image") => Some(json!({"type": "image", "source": {"type": "base64", "media_type": c["mimeType"], "data": c["data"]}})),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    (content, v["isError"].as_bool().unwrap_or(false))
}

/// The run is one commit scope, so it is one undo step however many commands it ran.
pub fn run<M: Model>(model: &mut M, cfg: &AgentConfig, e: &mut Engine, goal: &str, log: &mut dyn FnMut(&str)) -> RunStats {
    let Some(d) = dispatch(e) else {
        return RunStats { stop: "no command registry".into(), ..Default::default() };
    };
    let Some(reg) = d.as_any().downcast_ref::<Registry>() else {
        return RunStats { stop: "no command registry".into(), ..Default::default() };
    };
    let scoped = e.s_mut().is_ok_and(|s| {
        s.begin_scope();
        true
    });
    let st = run_turns(model, cfg, e, reg, goal, log);
    if scoped {
        if let Ok(s) = e.s_mut() {
            s.end_scope(&format!("Agent run: {goal}"));
        }
    }
    st
}

fn run_turns<M: Model>(model: &mut M, cfg: &AgentConfig, e: &mut Engine, reg: &Registry, goal: &str, log: &mut dyn FnMut(&str)) -> RunStats {
    let mut st = RunStats::default();
    let system = format!("{SYSTEM}\n\n# Board\n{}", e.info().unwrap_or_default());
    let tool_list = tools(reg, &cfg.deny);
    let mut messages = vec![json!({"role": "user", "content": format!("Goal: {goal}")})];
    for _ in 0..cfg.max_turns {
        st.turns += 1;
        let mut body = json!({
            "model": cfg.model, "max_tokens": cfg.max_tokens, "stream": true, "system": system,
            "tools": tool_list.clone(), "output_config": {"effort": cfg.effort},
            "cache_control": {"type": "ephemeral"}, "messages": messages,
            "thinking": {"type": "adaptive", "block_binding": {"prefix_mismatch_behavior": "drop_block"}},
            "_betas": ["thinking-binding-controls-2026-08-01"],
        });
        if cfg.fallbacks {
            body["fallbacks"] = json!("default");
            body["_betas"].as_array_mut().unwrap().push(json!("server-side-fallback-2026-07-01"));
        }
        let mut blocks: Vec<Value> = Vec::new();
        let mut json_buf: Vec<String> = Vec::new();
        let mut stop = String::new();
        let r = model.stream(&body, &mut |ev| {
            match ev {
                Event::BlockStart { index, block } => {
                    while blocks.len() <= index {
                        blocks.push(Value::Null);
                        json_buf.push(String::new());
                    }
                    blocks[index] = block;
                }
                Event::TextDelta { index, text } => {
                    let s = blocks[index]["text"].as_str().unwrap_or("").to_owned() + &text;
                    blocks[index]["text"] = json!(s);
                }
                Event::ThinkingDelta { index, text } => {
                    let s = blocks[index]["thinking"].as_str().unwrap_or("").to_owned() + &text;
                    blocks[index]["thinking"] = json!(s);
                }
                Event::SignatureDelta { index, sig } => {
                    let s = blocks[index]["signature"].as_str().unwrap_or("").to_owned() + &sig;
                    blocks[index]["signature"] = json!(s);
                }
                Event::InputJsonDelta { index, json } => json_buf[index].push_str(&json),
                Event::BlockStop { .. } => {}
                Event::Stop { reason } => stop = reason,
            }
            true
        });
        match r {
            Ok(u) => st.usage.add(u),
            Err(err) => {
                log(&format!("model error: {err}"));
                st.stop = err;
                return st;
            }
        }
        if stop == "refusal" {
            st.stop = "refusal".into();
            return st;
        }
        // Finalise tool inputs (validate: eager streaming means the server did not).
        let mut results = Vec::new();
        let mut tl = String::new();
        for (i, b) in blocks.iter_mut().enumerate() {
            if b["type"] == "tool_use" {
                let raw = if json_buf[i].is_empty() { "{}" } else { &json_buf[i] };
                let id = b["id"].clone();
                match serde_json::from_str::<Value>(raw) {
                    Ok(input) => {
                        b["input"] = input.clone();
                        let name = b["name"].as_str().unwrap_or("").to_owned();
                        tl.push_str(&format!("{name} {input}\n"));
                        let (content, is_error) = call(e, reg, &cfg.deny, &name, &input);
                        st.lines += 1;
                        if is_error {
                            st.rejects += 1;
                        }
                        st.images += content.iter().filter(|c| c["type"] == "image").count();
                        if cfg.verbose {
                            let first = content.first().and_then(|c| c["text"].as_str()).unwrap_or("");
                            log(&format!("{name} {input} => {}", first.lines().next().unwrap_or("")));
                        }
                        results.push(json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error}));
                    }
                    Err(_) => {
                        b["input"] = json!({});
                        results.push(json!({"type": "tool_result", "tool_use_id": id, "content": "INVALID_JSON: tool input was not valid JSON; re-issue the call", "is_error": true}));
                    }
                }
            }
        }
        st.transcript.push(tl);
        blocks.retain(|b| !b.is_null());
        messages.push(json!({"role": "assistant", "content": blocks}));
        if results.is_empty() {
            // A reply with no tool call ends the run: the tool list has no `done`.
            if stop == "end_turn" {
                st.finished = true;
                st.stop = "end_turn".into();
                return st;
            }
            messages.push(json!({"role": "user", "content": "Continue."}));
        } else {
            messages.push(json!({"role": "user", "content": results}));
        }
    }
    st.stop = "max turns".into();
    st
}
