//! Baseline harness: the same engine exposed as ordinary JSON tool calls (one action per call).
//! Used by `ticad bench` to measure what the streaming tl harness saves.

use crate::model::{Event, Model};
use crate::{AgentConfig, RunStats};
use base64::Engine as _;
use serde_json::{json, Value};
use ticad_engine::{Engine, Reply};

pub const SYSTEM: &str = "You are laying out a printed circuit board in ticad using tools. Coordinates are mm, +x right, +y DOWN. Layers F.Cu/B.Cu/In1.Cu or L1..Ln. Route one connection at a time: route_begin at a pad, route_to points (each checked against clearance rules; a rejection names the blocker and the furthest legal point), route_via to change layers, route_to with a pad to finish, then route_commit. Use net/footprint for exact pad positions and view (choose a vision-token budget) to look. drc checks the design rules, zones_fill refills copper zones (do this after routing, before drc), rip_net rips up a net. Call done when the goal is met.";

fn tool(name: &str, desc: &str, props: Value, req: &[&str]) -> Value {
    json!({"name": name, "description": desc, "eager_input_streaming": true,
           "input_schema": {"type": "object", "properties": props, "required": req, "additionalProperties": false}})
}

pub fn tools() -> Vec<Value> {
    let xy = json!({"x": {"type": "number"}, "y": {"type": "number"}});
    vec![
        tool("route_begin", "Start a route at a pad like U3.7, optionally with a track width in mm.", json!({"pad": {"type": "string"}, "layer": {"type": "string"}, "width": {"type": "number"}}), &["pad"]),
        tool("route_to", "Straight segment to x,y (mm) or to a pad.", json!({"x": {"type": "number"}, "y": {"type": "number"}, "pad": {"type": "string"}}), &[]),
        tool("route_via", "Via at the head; continue on layer.", json!({"layer": {"type": "string"}}), &["layer"]),
        tool("route_undo", "Undo route steps.", json!({"steps": {"type": "integer"}}), &[]),
        tool("route_commit", "Commit the active route.", json!({}), &[]),
        tool("route_abort", "Discard the active route.", json!({}), &[]),
        tool("view", "Render a region: centre x,y, size w,h mm, token budget.", json!({"x": {"type": "number"}, "y": {"type": "number"}, "w": {"type": "number"}, "h": {"type": "number"}, "tokens": {"type": "integer"}}), &[]),
        tool("probe", "What copper is at x,y.", xy, &["x", "y"]),
        tool("net", "Net details incl. pads and unrouted connections.", json!({"net": {"type": "string"}}), &["net"]),
        tool("footprint", "Footprint pads with absolute positions.", json!({"reference": {"type": "string"}}), &["reference"]),
        tool("unrouted", "List unrouted connections.", json!({"limit": {"type": "integer"}}), &[]),
        tool("drc", "Design rule check, optionally limited to a region x0,y0,x1,y1 (mm).", json!({"x0": {"type": "number"}, "y0": {"type": "number"}, "x1": {"type": "number"}, "y1": {"type": "number"}}), &[]),
        tool("zones_fill", "Refill copper zones.", json!({}), &[]),
        tool("rip_net", "Rip up all tracks and vias of a net.", json!({"net": {"type": "string"}}), &["net"]),
        tool("done", "Finish.", json!({}), &[]),
    ]
}

/// The tl line equivalent to a tool call (for replay).
pub fn to_tl(name: &str, a: &Value) -> String {
    let f = |k: &str| a.get(k).and_then(|v| v.as_f64());
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let xy = || format!("{},{}", f("x").unwrap_or(0.0), f("y").unwrap_or(0.0));
    match name {
        "route_begin" => {
            let w = f("width").map(|w| format!(" w{w}")).unwrap_or_default();
            format!("@{} {}{w}", s("pad"), s("layer")).trim_end().replace("  ", " ")
        }
        "drc" => match (f("x0"), f("y0"), f("x1"), f("y1")) {
            (Some(a), Some(b), Some(c), Some(d)) => format!("drc {a},{b},{c},{d}"),
            _ => "drc".into(),
        },
        "zones_fill" => "fill".into(),
        "rip_net" => format!("rip {}", s("net")),
        "route_to" if !s("pad").is_empty() => format!("> @{}", s("pad")),
        "route_to" => format!("> {}", xy()),
        "route_via" => format!("v {}", s("layer")),
        "route_undo" => format!("u {}", a.get("steps").and_then(|v| v.as_u64()).unwrap_or(1)),
        "route_commit" => ".".into(),
        "route_abort" => "x".into(),
        "view" => {
            let mut l = "?v".to_string();
            if let (Some(x), Some(y)) = (f("x"), f("y")) {
                l += &format!(" {x},{y}");
                if let Some(w) = f("w") {
                    l += &format!(" {w}x{}", f("h").unwrap_or(w));
                }
            }
            if let Some(t) = a.get("tokens").and_then(|v| v.as_u64()) {
                l += &format!(" t{t}");
            }
            l
        }
        "probe" => format!("?p {}", xy()),
        "net" => format!("?n {}", s("net")),
        "footprint" => format!("?fp {}", s("reference")),
        "unrouted" => "?u".into(),
        "done" => "done".into(),
        other => format!("# unknown tool {other}"),
    }
}

fn call(e: &mut Engine, name: &str, a: &Value) -> Reply {
    let f = |k: &str| a.get(k).and_then(|v| v.as_f64());
    let s = |k: &str| a.get(k).and_then(|v| v.as_str());
    let t = |r: Result<String, ticad_engine::EngineError>| r.map(Reply::text).unwrap_or_else(|e| Reply::error(e.0));
    let rp = |r: Result<Reply, ticad_engine::EngineError>| r.unwrap_or_else(|e| Reply::error(e.0));
    e.route_image.enabled = false;
    match name {
        "route_begin" => rp(e.route_begin(s("pad").unwrap_or(""), s("layer"), f("width"), None)),
        "drc" => {
            let region = match (f("x0"), f("y0"), f("x1"), f("y1")) {
                (Some(a), Some(b), Some(c), Some(d)) => Some(ticad_model::Rect::from_points(ticad_model::Point::mm(a, b), ticad_model::Point::mm(c, d))),
                _ => None,
            };
            t(e.drc(region, 20))
        }
        "zones_fill" => t(e.fill_zones()),
        "rip_net" => t(e.rip_net(s("net").unwrap_or(""))),
        "route_to" => match (s("pad"), f("x"), f("y")) {
            (Some(p), _, _) => rp(e.route_to_pad(p)),
            (None, Some(x), Some(y)) => rp(e.route_to(x, y)),
            _ => Reply::error("give x,y or pad"),
        },
        "route_via" => rp(e.route_via(s("layer").unwrap_or("B.Cu"))),
        "route_undo" => rp(e.route_undo(a.get("steps").and_then(|v| v.as_u64()).unwrap_or(1) as usize)),
        "route_commit" => t(e.route_commit()),
        "route_abort" => t(e.route_abort()),
        "view" => {
            let c = f("x").zip(f("y"));
            let sz = f("w").map(|w| (w, f("h").unwrap_or(w)));
            rp(e.view_simple(c, sz, a.get("tokens").and_then(|v| v.as_u64()).map(|v| v as u32), ticad_render::LayerFilter::Default, None))
        }
        "probe" => t(e.probe(ticad_model::Point::mm(f("x").unwrap_or(0.0), f("y").unwrap_or(0.0)), None, 0)),
        "net" => t(e.net(s("net").unwrap_or(""))),
        "footprint" => t(e.footprint(s("reference").unwrap_or(""))),
        "unrouted" => t(e.unrouted(a.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize)),
        "done" => Reply::text("done"),
        _ => Reply::error(format!("unknown tool {name}")),
    }
}

pub fn run<M: Model>(model: &mut M, cfg: &AgentConfig, e: &mut Engine, goal: &str, log: &mut dyn FnMut(&str)) -> RunStats {
    let mut st = RunStats::default();
    let system = format!("{SYSTEM}\n\n# Board\n{}", e.info().unwrap_or_default());
    let mut messages = vec![json!({"role": "user", "content": format!("Goal: {goal}")})];
    for _ in 0..cfg.max_turns {
        st.turns += 1;
        let mut body = json!({
            "model": cfg.model, "max_tokens": cfg.max_tokens, "stream": true, "system": system,
            "tools": tools(), "output_config": {"effort": cfg.effort},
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
        let mut finished = false;
        let mut tl = String::new();
        for (i, b) in blocks.iter_mut().enumerate() {
            if b["type"] == "tool_use" {
                let raw = if json_buf[i].is_empty() { "{}" } else { &json_buf[i] };
                let id = b["id"].clone();
                match serde_json::from_str::<Value>(raw) {
                    Ok(input) => {
                        b["input"] = input.clone();
                        let name = b["name"].as_str().unwrap_or("").to_owned();
                        tl.push_str(&to_tl(&name, &input));
                        tl.push('\n');
                        let rep = call(e, &name, &input);
                        st.lines += 1;
                        if rep.is_error {
                            st.rejects += 1;
                        }
                        if name == "done" {
                            finished = true;
                        }
                        if cfg.verbose {
                            log(&format!("{name} {input} => {}", rep.text.lines().next().unwrap_or("")));
                        }
                        let mut content = vec![json!({"type": "text", "text": rep.text})];
                        if let Some(png) = rep.png {
                            st.images += 1;
                            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png",
                                "data": base64::engine::general_purpose::STANDARD.encode(png)}}));
                        }
                        results.push(json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": rep.is_error}));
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
        if finished {
            st.finished = true;
            st.stop = "done".into();
            return st;
        }
        if results.is_empty() {
            if stop == "end_turn" {
                st.stop = "end_turn without done".into();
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
