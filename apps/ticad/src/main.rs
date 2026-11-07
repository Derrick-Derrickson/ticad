//! ticad command-line entry point.

use std::path::PathBuf;
use ticad_engine::Engine;

const USAGE: &str = "\
ticad — AI-native PCB layout

USAGE:
  ticad mcp [BOARD] [--http ADDR]   serve MCP over stdio, or streamable HTTP at ADDR/mcp
  ticad info BOARD                  board summary
  ticad drc BOARD                   run native DRC
  ticad view BOARD OUT.png [TOKENS] [X Y W H]
                                    render a view
  ticad exec BOARD SCRIPT [OUT]     run a ticad-language script (- = stdin), optionally save
  ticad agent BOARD [--goal TEXT]   run the native Claude harness on BOARD
  ticad bench [ARGS]                AI layout benchmark
  ticad exittest views|route [ARGS] live plan exit tests (Phase 2 vision, Phase 3 full re-route)
  ticad serve PORT BOARD            persistent engine on 127.0.0.1:PORT (tl over TCP)
  ticad send PORT < script.tl       run tl on a serve'd engine; views saved as PNG files
  ticad gui [BOARD]                 GPU user interface
  ticad fab BOARD DIR               Gerber X2 + Excellon fabrication outputs
  ticad netlist BOARD NET [OUT]     update pad nets from a KiCad .net netlist
";

fn open(path: &str) -> Engine {
    let mut e = Engine::new();
    if let Err(err) = e.open(&PathBuf::from(path)) {
        eprintln!("ticad: {err}");
        std::process::exit(1);
    }
    e
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str);
    match cmd {
        Some("mcp") => {
            let http = flag(&args, "--http");
            let args: Vec<String> = {
                let mut v = args.clone();
                if let Some(i) = v.iter().position(|a| a == "--http") {
                    v.drain(i..(i + 2).min(v.len()));
                }
                v
            };
            let mut e = Engine::new();
            if let Some(p) = args.get(1) {
                if let Err(err) = e.open(&PathBuf::from(p)) {
                    eprintln!("ticad: {err}");
                    std::process::exit(1);
                }
            }
            let rt = tokio::runtime::Runtime::new().expect("tokio");
            let served = match http {
                Some(addr) => rt.block_on(ticad_mcp::serve_http(e, &addr)),
                None => rt.block_on(ticad_mcp::serve_stdio(e)),
            };
            if let Err(err) = served {
                eprintln!("ticad mcp: {err}");
                std::process::exit(1);
            }
        }
        Some("info") if args.len() >= 2 => print!("{}", open(&args[1]).info().unwrap()),
        Some("drc") if args.len() >= 2 => print!("{}", open(&args[1]).drc(None, 1000).unwrap()),
        Some("view") if args.len() >= 3 => {
            let mut e = open(&args[1]);
            let tokens = args.get(3).and_then(|t| t.parse().ok());
            let f: Vec<f64> = args.iter().skip(4).filter_map(|s| s.parse().ok()).collect();
            let (c, s) = if f.len() == 4 { (Some((f[0], f[1])), Some((f[2], f[3]))) } else { (None, None) };
            match e.view_simple(c, s, tokens, ticad_render::LayerFilter::Default, None) {
                Ok(r) => {
                    std::fs::write(&args[2], r.png.unwrap()).unwrap();
                    println!("{}", r.text);
                }
                Err(err) => {
                    eprintln!("ticad: {err}");
                    std::process::exit(1);
                }
            }
        }
        Some("exec") if args.len() >= 3 => {
            let mut e = open(&args[1]);
            let script = if args[2] == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).unwrap();
                s
            } else {
                std::fs::read_to_string(&args[2]).expect("script")
            };
            let res = ticad_dsl::exec_script(&mut e, &script, true);
            print!("{}", ticad_dsl::summarize(&res));
            if let Some(out) = args.get(3) {
                println!("{}", e.save(Some(std::path::Path::new(out))).unwrap());
            }
        }
        Some("agent") if args.len() >= 2 => {
            let mut e = open(&args[1]);
            let goal = flag(&args, "--goal").unwrap_or_else(|| "Route all unrouted connections without design-rule violations.".into());
            let mut cfg = ticad_agent::AgentConfig::default();
            if let Some(m) = flag(&args, "--model") {
                cfg.model = m;
            }
            if let Some(ef) = flag(&args, "--effort") {
                cfg.effort = ef;
            }
            let model = match ticad_agent::model::Anthropic::from_env() {
                Ok(m) => m,
                Err(err) => {
                    eprintln!("ticad agent: {err}");
                    std::process::exit(1);
                }
            };
            let mut a = ticad_agent::Agent::new(model, cfg, &e, &goal);
            let st = a.run(&mut e, &mut |s| eprintln!("{s}"));
            eprintln!("{st:?}");
            if let Some(out) = flag(&args, "--out") {
                println!("{}", e.save(Some(std::path::Path::new(&out))).unwrap());
            }
        }
        Some("bench") => bench(&args),
        Some("exittest") => exittest(&args),
        Some("serve") if args.len() >= 3 => serve(&args[1], &args[2]),
        Some("send") if args.len() >= 2 => send(&args[1]),
        Some("netlist") if args.len() >= 3 => {
            let mut e = open(&args[1]);
            println!("{}", e.import_netlist(std::path::Path::new(&args[2])).unwrap_or_else(|x| x.0));
            if let Some(out) = args.get(3) {
                println!("{}", e.save(Some(std::path::Path::new(out))).unwrap());
            }
        }
        Some("fab") if args.len() >= 3 => print!("{}\n", open(&args[1]).fab_export(std::path::Path::new(&args[2])).unwrap()),
        Some("gui") if args.iter().any(|a| a == "--snapshot") => {
            // ticad gui BOARD --snapshot OUT.png [--tl "cmd;cmd"]
            let out = flag(&args, "--snapshot").unwrap();
            let tl: Vec<String> = flag(&args, "--tl").map(|s| s.split(';').map(str::to_owned).collect()).unwrap_or_default();
            if let Err(err) = ticad_ui::snapshot(args.get(1).filter(|a| !a.starts_with("--")).map(PathBuf::from), std::path::Path::new(&out), [1600, 1000], &tl) {
                eprintln!("ticad gui: {err}");
                std::process::exit(1);
            }
        }
        Some("gui") => {
            if let Err(err) = ticad_ui::run(args.get(1).map(PathBuf::from)) {
                eprintln!("ticad gui: {err}");
                std::process::exit(1);
            }
        }
        _ => print!("{USAGE}"),
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

/// ticad bench [--corpus DIR] [--nets N] [--modes native,tools] [--oracle] [--model M] [--auto] [--stop-on-query] [--out DIR] [--repeat N]
fn bench(args: &[String]) {
    use ticad_agent::bench::*;
    let root = PathBuf::from(flag(args, "--corpus").unwrap_or_else(|| "corpus/boards".into()));
    let n: usize = flag(args, "--nets").and_then(|s| s.parse().ok()).unwrap_or(4);
    let oracle = args.iter().any(|a| a == "--oracle");
    let modes: Vec<Mode> = flag(args, "--modes")
        .unwrap_or_else(|| if oracle { "native".into() } else { "native,tools".into() })
        .split(',')
        .map(|m| if m == "tools" { Mode::Tools } else { Mode::Native })
        .collect();
    // Manual routing by default so both modes have the same capabilities (tools mode has no auto-router).
    let mut cfg = ticad_agent::AgentConfig {
        verbose: args.iter().any(|a| a == "-v"),
        manual: !args.iter().any(|a| a == "--auto"),
        stop_on_query: args.iter().any(|a| a == "--stop-on-query"),
        ..Default::default()
    };
    let out = flag(args, "--out").map(PathBuf::from);
    let repeat: usize = flag(args, "--repeat").and_then(|s| s.parse().ok()).unwrap_or(1);
    if let Some(m) = flag(args, "--model") {
        cfg.model = m;
    }
    let tasks = default_tasks(&root, n);
    let mut rows = Vec::new();
    for rep in 0..repeat {
    let out = out.as_ref().map(|d| if repeat > 1 { d.join(format!("run{}", rep + 1)) } else { d.clone() });
    for t in &tasks {
        for &mode in &modes {
            let mut log = |s: &str| eprintln!("{s}");
            let score = if oracle {
                let (orig, _) = ticad_model::load(&t.board).unwrap();
                let model = ticad_agent::model::Scripted { turns: vec![oracle_script(&orig, &t.nets)], requests: vec![] };
                run_task(model, mode, t, &cfg, out.as_deref(), &mut log)
            } else {
                let model = ticad_agent::model::Anthropic::from_env().unwrap_or_else(|e| {
                    eprintln!("ticad bench: {e} (or use --oracle for an offline run)");
                    std::process::exit(1)
                });
                run_task(model, mode, t, &cfg, out.as_deref(), &mut log)
            };
            println!("{}", score.row());
            rows.push(score);
        }
    }
    }
    print!("\n{}", summary(&rows));
}

/// ticad exittest views [--board B] [--pads N] | route [--board B] [--out DIR] [--turns N]
fn exittest(args: &[String]) {
    use ticad_agent::exittest;
    let model = ticad_agent::model::Anthropic::from_env().unwrap_or_else(|e| {
        eprintln!("ticad exittest: {e}");
        std::process::exit(1)
    });
    let mut cfg = ticad_agent::AgentConfig { verbose: args.iter().any(|a| a == "-v"), ..Default::default() };
    if let Some(m) = flag(args, "--model") {
        cfg.model = m;
    }
    if let Some(t) = flag(args, "--turns").and_then(|s| s.parse().ok()) {
        cfg.max_turns = t;
    }
    let mut log = |s: &str| eprintln!("{s}");
    match args.get(1).map(String::as_str) {
        Some("views") => {
            let board = PathBuf::from(flag(args, "--board").unwrap_or_else(|| "corpus/boards/pic_programmer/pic_programmer.kicad_pcb".into()));
            let n = flag(args, "--pads").and_then(|s| s.parse().ok()).unwrap_or(8);
            let tl = flag(args, "--transcript").map(PathBuf::from);
            let r = exittest::views(model, &board, n, &cfg, tl.as_deref(), &mut log);
            print!("{}", r.report);
            let u = &r.stats.usage;
            println!(
                "phase 2 vision test: {}/{} pads reported, max error {:.3} mm (target < 0.1) | turns {} images {} | tokens in {} cache_w {} cache_r {} out {} => {}",
                r.found, r.asked, r.max_err_mm, r.stats.turns, r.stats.images, u.input, u.cache_write, u.cache_read, u.output,
                if r.found == r.asked && r.max_err_mm < 0.1 { "PASS" } else { "FAIL" }
            );
        }
        Some("route") => {
            let board = PathBuf::from(flag(args, "--board").unwrap_or_else(|| "corpus/boards/ecc83/ecc83-pp.kicad_pcb".into()));
            let out = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "bench/exittest-route".into()));
            let r = exittest::route(model, &board, &out, &cfg, &mut log);
            println!("{}", r.report);
            let u = &r.stats.usage;
            println!(
                "phase 3 re-route test: {} unrouted, {} new violations | turns {} lines {} rejects {} images {} | tokens in {} cache_w {} cache_r {} out {} | saved to {} => {}",
                r.unrouted, r.new_violations, r.stats.turns, r.stats.lines, r.stats.rejects, r.stats.images, u.input, u.cache_write, u.cache_read, u.output,
                out.display(),
                if r.unrouted == 0 && r.new_violations == 0 { "PASS (confirm with kicad-cli)" } else { "FAIL" }
            );
        }
        _ => eprintln!("usage: ticad exittest views [--board B] [--pads N] | route [--board B] [--out DIR] [--turns N]"),
    }
}

/// Persistent engine: each connection sends tl text (until EOF); lines run in order and stop at
/// the first line needing attention, like the streaming harness. Views are written to PNG files.
fn serve(port: &str, board: &str) {
    use std::io::{Read, Write};
    let mut e = open(board);
    let listener = std::net::TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    eprintln!("ticad serve: {board} on 127.0.0.1:{port}");
    let mut n = 0;
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let mut text = String::new();
        if s.read_to_string(&mut text).is_err() {
            continue;
        }
        let mut out = String::new();
        let mut results = Vec::new();
        for line in text.lines() {
            if let Some(r) = ticad_dsl::exec_line(&mut e, line) {
                let stop = r.needs_attention;
                results.push(r);
                if stop {
                    break;
                }
            }
        }
        out.push_str(&ticad_dsl::summarize(&results));
        for r in &results {
            if let Some(png) = &r.reply.png {
                n += 1;
                let p = format!("/tmp/ticad-view-{port}-{n}.png");
                std::fs::write(&p, png).ok();
                out.push_str(&format!("[image saved: {p}]\n"));
            }
        }
        let executed = results.len();
        let total = text.lines().filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#')).count();
        if executed < total {
            out.push_str(&format!("[stopped after {executed} of {total} lines; the rest were not run]\n"));
        }
        let _ = s.write_all(out.as_bytes());
    }
}

fn send(port: &str) {
    use std::io::{Read, Write};
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect (is ticad serve running?)");
    s.write_all(text.as_bytes()).unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    print!("{out}");
}
