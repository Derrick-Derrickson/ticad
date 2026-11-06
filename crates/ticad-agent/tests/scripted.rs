use std::path::Path;
use ticad_agent::model::Scripted;
use ticad_agent::*;
use ticad_engine::Engine;

#[test]
fn scripted_agent_routes_and_recovers_from_reject() {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let turns = vec![
        // Turn 1: route one net, then try a bad segment on another; the stream must stop at the REJECT.
        "@RV3.2\n> @C10.1\n.\n@IC1.5\n> 195,110.145\n> 300,300\n".to_string(),
        // Turn 2: react: abort and look.
        "x\n?v fit:ref:IC1 t128\n".to_string(),
        "done\n".to_string(),
    ];
    let model = Scripted { turns, requests: vec![] };
    let mut agent = Agent::new(model, AgentConfig { verbose: false, ..Default::default() }, &e, "route Net-(C10-Pad1)");
    let mut logs = Vec::new();
    let st = agent.run(&mut e, &mut |s| logs.push(s.to_owned()));
    assert!(st.finished, "{st:?}");
    assert_eq!(st.turns, 3);
    assert_eq!(st.rejects, 1);
    assert_eq!(st.images, 1);
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before - 1);
    // The echoed assistant turn 1 must end at the rejected line (later lines were never run).
    let a1 = agent.messages[1]["content"][0]["text"].as_str().unwrap();
    assert!(a1.ends_with("> 195,110.145\n"), "{a1:?}");
    assert!(!a1.contains("300,300"));
    // Transcript alternates user/assistant and starts with user.
    for (i, m) in agent.messages.iter().enumerate() {
        assert_eq!(m["role"], if i % 2 == 0 { "user" } else { "assistant" });
    }
    // The request body is well-formed for the API.
    let body = &agent.model.requests[0];
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["cache_control"]["type"], "ephemeral");
}
