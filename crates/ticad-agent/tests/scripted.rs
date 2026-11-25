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

#[test]
fn batched_queries_do_not_cut_the_turn_and_old_images_are_stubbed() {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    // Each turn asks for three views; with batching all three run in the same turn.
    let look = "?v fit:ref:IC1 t64\n?v fit:ref:RV3 t64\n?v fit:ref:C10 t64\n".to_string();
    let turns = vec![look.clone(), "Let me check the area again.\n".to_string() + &look, look, "done\n".into()];
    let model = Scripted { turns, requests: vec![] };
    let cfg = AgentConfig { verbose: false, max_images: 4, ..Default::default() };
    let mut agent = Agent::new(model, cfg, &e, "look around");
    let st = agent.run(&mut e, &mut |_| {});
    assert!(st.finished, "{st:?}");
    assert_eq!(st.turns, 4, "views and prose must not end a turn early");
    assert_eq!(st.lines, 11, "9 views + 1 ignored note + done");
    assert_eq!(st.rejects, 0);
    let imgs: usize = agent.messages.iter().filter_map(|m| m["content"].as_array()).map(|c| c.iter().filter(|b| b["type"] == "image").count()).sum();
    assert!(imgs <= 4, "kept {imgs} images");
    let stubs = serde_json::to_string(&agent.messages).unwrap().matches("older image removed").count();
    assert!(stubs > 0);
}

#[test]
fn bench_tasks_never_write_to_the_source_board() {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let before = std::fs::read(&board).unwrap();
    let (b, _) = ticad_model::load(&board).unwrap();
    let task = ticad_agent::bench::Task { nets: ticad_agent::bench::pick_nets(&b, 1), board: board.clone() };
    // A model that rips more copper and saves without a path.
    let model = Scripted { turns: vec!["rip GND\nsave\ndone\n".into()], requests: vec![] };
    let cfg = AgentConfig { verbose: false, ..Default::default() };
    let _ = ticad_agent::bench::run_task(model, ticad_agent::bench::Mode::Native, &task, &cfg, None, &mut |_| {});
    assert!(std::fs::read(&board).unwrap() == before, "source board was modified");
}

#[test]
fn vision_test_refuses_coordinate_queries_and_route_commands() {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let model = Scripted {
        turns: vec!["?v fit:board t64\nfound R1.1 at 1,2\n".into(), "?fp R1\n".into(), "@R1.1\n".into(), "?v fit:pad:R1.1 t64\n".into(), "done\n".into()],
        requests: vec![],
    };
    let cfg = AgentConfig { verbose: false, ..Default::default() };
    let r = ticad_agent::exittest::views(model, &board, 2, &cfg, None, &mut |_| {});
    assert_eq!(r.stats.rejects, 3, "?fp, @pad and fit:pad must be refused");
    assert_eq!(r.stats.images, 1);
    assert!(r.report.contains("not reported") || r.report.contains("said"));
}

fn ping_registry() -> ticad_edit::Registry {
    let mut reg = ticad_edit::commands::registry();
    let spec = ticad_edit::CommandSpec::new("test.ping", "Answer pong");
    reg.register(spec, Box::new(|_e, _p| ticad_engine::Reply::text("pong"))).unwrap();
    reg
}

#[test]
fn agent_tool_list_is_the_registry() {
    let reg = ticad_edit::commands::registry();
    let deny = vec!["route.auto".to_string(), "check.drc".to_string()];
    let denied: Vec<String> = deny.iter().map(|d| ticad_mcp::generated::tool_name(reg.get(d).expect("deny names a command ID"))).collect();
    let all: Vec<String> = ticad_mcp::generated::tools(&reg).iter().map(|t| t.name.to_string()).collect();
    let want: Vec<String> = all.iter().filter(|n| !denied.contains(n)).cloned().collect();
    let got: Vec<String> = ticad_agent::toolagent::tools(&reg, &deny).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), all.len() - 2);
}

#[test]
fn agent_tl_runs_any_registry_command() {
    let mut e = Engine::new();
    e.set_dispatch(std::sync::Arc::new(ping_registry()));
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    // A long registry ID, a short form and the test command registered above, then done.
    let turns = vec!["test.ping\n?u\nquery.unrouted\n".to_string(), "done\n".to_string()];
    let model = Scripted { turns, requests: vec![] };
    let mut agent = Agent::new(model, AgentConfig { verbose: false, ..Default::default() }, &e, "run registry commands");
    let st = agent.run(&mut e, &mut |_| {});
    assert!(st.finished, "{st:?}");
    assert_eq!(st.rejects, 0, "{st:?}");
    assert_eq!(st.lines, 4);
    let results = agent.messages[2]["content"][0]["text"].as_str().unwrap();
    assert!(results.contains("test.ping => pong"), "{results}");
}

#[test]
fn agent_run_accepts_as_one_undo_step() {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let entries = e.s().unwrap().history().len();
    // Two routed connections in one run: several commits, one history entry.
    let turns = vec!["@RV3.2\n> @C10.1\n.\n@IC1.5\n> @C10.1\n.\n".to_string(), "done\n".to_string()];
    let model = Scripted { turns, requests: vec![] };
    let mut agent = Agent::new(model, AgentConfig { verbose: false, ..Default::default() }, &e, "route two nets");
    let st = agent.run(&mut e, &mut |_| {});
    assert!(st.finished, "{st:?}");
    assert!(ticad_engine::unrouted_count(e.board().unwrap()) < before);
    assert_eq!(e.s().unwrap().history().len(), entries + 1, "one run is one undo step");
    e.undo().unwrap();
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before);
}

fn multichannel() -> Engine {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    e
}

#[test]
fn agent_run_can_be_discarded() {
    let mut e = multichannel();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let entries = e.s().unwrap().history().len();
    let file_before = e.s().unwrap().to_kicad_string();
    let turns = vec!["@RV3.2\n> @C10.1\n.\n".to_string(), "done\n".to_string()];
    let mut agent = Agent::new(Scripted { turns, requests: vec![] }, AgentConfig { verbose: false, ..Default::default() }, &e, "route a net");
    let st = agent.run_then(&mut e, &mut |_| {}, false);
    assert!(st.finished && !st.accepted, "{st:?}");
    assert_eq!(st.rejects, 0, "{st:?}");
    // The run did route on its copy, and none of that reached the board.
    assert_eq!(st.lines, 4, "{st:?}");
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before);
    assert_eq!(e.s().unwrap().history().len(), entries);
    assert_eq!(e.s().unwrap().to_kicad_string(), file_before);
}

#[test]
fn undo_before_the_run_commits_anything_leaves_the_users_history_alone() {
    let mut e = multichannel();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    // The user's own edit: rip up a routed net, one history entry.
    let net = {
        let b = e.board().unwrap();
        let t = b.tracks.iter().next().expect("the board has a track");
        b.nets[t.net.0 as usize].clone()
    };
    e.rip_net(&net).unwrap();
    let entries = e.s().unwrap().history().len();
    let ripped = ticad_engine::unrouted_count(e.board().unwrap());
    assert!(ripped > before);
    let turns = vec!["undo\ndone\n".to_string()];
    let mut agent = Agent::new(Scripted { turns, requests: vec![] }, AgentConfig { verbose: true, ..Default::default() }, &e, "undo");
    let mut logs = Vec::new();
    let st = agent.run(&mut e, &mut |s| logs.push(s.to_owned()));
    assert!(st.finished, "{st:?}");
    assert!(logs.join("\n").contains("nothing to undo"), "{logs:?}");
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), ripped);
    assert_eq!(e.s().unwrap().history().len(), entries, "the run added no undo step");
    // The user's own undo still works.
    e.undo().unwrap();
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before);
}

#[test]
fn undo_inside_a_run_undoes_the_runs_own_commit() {
    let mut e = multichannel();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let entries = e.s().unwrap().history().len();
    // Route, undo that route, then route for real: the run is still one undo step.
    let turns = vec!["@RV3.2\n> @C10.1\n.\nundo\n".to_string(), "@RV3.2\n> @C10.1\n.\ndone\n".to_string()];
    let mut agent = Agent::new(Scripted { turns, requests: vec![] }, AgentConfig { verbose: false, ..Default::default() }, &e, "route, undo, route");
    let st = agent.run(&mut e, &mut |_| {});
    assert!(st.finished && st.accepted, "{st:?}");
    assert_eq!(st.rejects, 0, "{st:?}");
    assert!(agent.messages[2]["content"][0]["text"].as_str().unwrap().contains("undone"));
    assert!(ticad_engine::unrouted_count(e.board().unwrap()) < before);
    assert_eq!(e.s().unwrap().history().len(), entries + 1);
    e.undo().unwrap();
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), before);
}

#[test]
fn system_prompt_lists_every_registry_command_but_the_denied_ones() {
    let mut e = multichannel();
    e.set_dispatch(std::sync::Arc::new(ping_registry()));
    let reg = ping_registry();
    let deny = vec!["check.drc".to_string()];
    let cfg = AgentConfig { verbose: false, deny: deny.clone(), ..Default::default() };
    let agent = Agent::new(Scripted { turns: vec![], requests: vec![] }, cfg, &e, "list");
    let p = agent.system_prompt();
    let listed = |spec: &ticad_edit::CommandSpec| p.contains(&format!("{}  ", ticad_edit::tl::usage(spec)));
    for spec in reg.iter() {
        if deny.contains(&spec.id) {
            assert!(!listed(spec), "denied {} is listed", spec.id);
        } else {
            assert!(listed(spec), "{} is missing from the prompt", spec.id);
        }
    }
    assert!(p.contains("test.ping"), "a plugin-style command is listed");
    assert!(!p.contains("{{COMMANDS}}"));
    // Manual mode leaves the auto-routing commands out, by ID and by short form.
    let manual = Agent::new(Scripted { turns: vec![], requests: vec![] }, AgentConfig { verbose: false, manual: true, ..Default::default() }, &e, "list");
    let m = manual.system_prompt();
    assert!(!m.lines().any(|l| l.starts_with("route.auto ") || l.starts_with("route.finish ")), "auto commands listed in manual mode");
    assert!(!m.contains(">> @R12.1"));
}

#[test]
fn tool_calls_are_transcribed_as_replayable_tl() {
    let reg = ping_registry();
    let name = ticad_mcp::generated::tool_name(reg.get("test.ping").unwrap());
    assert_eq!(ticad_agent::toolagent::tool_tl(&reg, &name, &serde_json::json!({})).as_deref(), Some("test.ping"));
    assert_eq!(ticad_agent::toolagent::tool_tl(&reg, "no_such_tool", &serde_json::json!({})), None);
}

fn run_turns(e: &mut Engine, turns: &[&str]) -> RunStats {
    let turns = turns.iter().map(|t| t.to_string()).collect();
    let mut agent = Agent::new(Scripted { turns, requests: vec![] }, AgentConfig { verbose: false, ..Default::default() }, e, "test");
    agent.run(e, &mut |_| {})
}

#[test]
fn checkpoint_restore_inside_a_run_does_not_land_the_rolled_back_work() {
    let mut reference = multichannel();
    let st = run_turns(&mut reference, &["@IC1.5\n> @R2.2\n.\ndone\n"]);
    assert!(st.accepted, "{st:?}");
    let want = reference.board().unwrap().tracks.len();

    let mut e = multichannel();
    let before = e.board().unwrap().tracks.len();
    let entries = e.s().unwrap().history().len();
    // Experiment on one connection, roll it back, then do the real one.
    let st = run_turns(&mut e, &["ck a\n@RV3.2\n> @C10.1\n.\nrs a\n@IC1.5\n> @R2.2\n.\ndone\n"]);
    assert!(st.finished && st.accepted && st.rejects == 0, "{st:?}");
    let got = e.board().unwrap().tracks.len();
    assert!(got > before);
    assert_eq!(got, want, "the rolled-back experiment must not land");
    assert_eq!(e.s().unwrap().history().len(), entries + 1);
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().tracks.len(), before);
}

#[test]
fn users_checkpoint_is_reachable_in_a_run_but_is_not_landed_as_operations() {
    let mut e = multichannel();
    e.s_mut().unwrap().checkpoint("mine");
    let tracks = e.board().unwrap().tracks.len();
    let st = run_turns(&mut e, &["rs mine\ndone\n"]);
    assert!(st.finished && st.rejects == 0, "{st:?}");
    assert!(!st.accepted, "{st:?}");
    assert!(st.stop.contains("checkpoint"), "{st:?}");
    assert_eq!(e.board().unwrap().tracks.len(), tracks);
}
