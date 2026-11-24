//! Offline proxy for the Phase 4 metric: the same routing actions written as tl lines vs as
//! JSON tool calls (+ their results), measured in bytes and estimated tokens (~4 bytes/token).
use serde_json::json;
use ticad_agent::bench::*;

fn main() {
    let root = std::path::Path::new("corpus/boards");
    let (mut tl_out, mut tl_in, mut js_out, mut js_in, mut actions) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for t in default_tasks(root, 40) {
        let (orig, _) = ticad_model::load(&t.board).unwrap();
        let script = oracle_script(&orig, &t.nets);
        let mut e = ticad_engine::Engine::new();
        e.open(&t.board).unwrap();
        e.route_image.enabled = false;
        for n in t.nets.iter() {
            let _ = e.rip_net(n);
        }
        let res = ticad_dsl::exec_script(&mut e, &script, true);
        tl_out += script.len();
        tl_in += ticad_dsl::summarize(&res).len();
        for (i, r) in res.iter().enumerate() {
            actions += 1;
            let toks: Vec<&str> = r.line.split_whitespace().collect();
            let (name, input) = match toks[0] {
                t if t.starts_with('@') => ("route_begin", json!({"from": &t[1..], "layer": toks.get(1), "net": toks.get(3)})),
                ">" => {
                    let xy: Vec<f64> = toks[1].split(',').filter_map(|v| v.parse().ok()).collect();
                    ("route_to", json!({"x": xy.first(), "y": xy.get(1)}))
                }
                "v" => ("route_via", json!({"layer": toks.get(1)})),
                "." => ("route_commit", json!({})),
                _ => ("done", json!({})),
            };
            let call = json!({"type": "tool_use", "id": format!("toolu_01{:022}", i), "name": name, "input": input});
            let result = json!({"type": "tool_result", "tool_use_id": format!("toolu_01{:022}", i), "content": [{"type": "text", "text": r.reply.text}]});
            js_out += call.to_string().len();
            js_in += result.to_string().len();
        }
    }
    let t = |b: usize| b / 4;
    println!("{actions} actions across the bench tasks");
    println!("tl:   model output ~{} tokens, results ~{} tokens", t(tl_out), t(tl_in));
    println!("JSON: model output ~{} tokens, results ~{} tokens", t(js_out), t(js_in));
    println!("output ratio {:.1}x, round-trip (out+in) ratio {:.1}x; JSON needs one API round trip per action ({actions}); tl one per rejection/query",
        js_out as f64 / tl_out as f64, (js_out + js_in) as f64 / (tl_out + tl_in) as f64);
}
