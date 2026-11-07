//! ticad command-line entry point.

use std::path::PathBuf;
use ticad_engine::Engine;

const USAGE: &str = "\
ticad — AI-native PCB layout

USAGE:
  ticad mcp [BOARD]                 serve MCP over stdio (optionally pre-open BOARD)
  ticad info BOARD                  board summary
  ticad drc BOARD                   run native DRC
  ticad view BOARD OUT.png [TOKENS] [X Y W H]
                                    render a view
  ticad exec BOARD SCRIPT [OUT]     run a ticad-language script (- = stdin), optionally save
  ticad agent BOARD [--goal TEXT]   run the native Claude harness on BOARD
  ticad bench [ARGS]                AI layout benchmark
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
            let mut e = Engine::new();
            if let Some(p) = args.get(1) {
                if let Err(err) = e.open(&PathBuf::from(p)) {
                    eprintln!("ticad: {err}");
                    std::process::exit(1);
                }
            }
            let rt = tokio::runtime::Runtime::new().expect("tokio");
            if let Err(err) = rt.block_on(ticad_mcp::serve_stdio(e)) {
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

/// ticad bench [--corpus DIR] [--nets N] [--modes native,tools] [--oracle] [--model M]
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
    let mut cfg = ticad_agent::AgentConfig { verbose: args.iter().any(|a| a == "-v"), ..Default::default() };
    if let Some(m) = flag(args, "--model") {
        cfg.model = m;
    }
    let tasks = default_tasks(&root, n);
    let mut rows = Vec::new();
    for t in &tasks {
        for &mode in &modes {
            let mut log = |s: &str| eprintln!("{s}");
            let score = if oracle {
                let (orig, _) = ticad_model::load(&t.board).unwrap();
                let model = ticad_agent::model::Scripted { turns: vec![oracle_script(&orig, &t.nets)], requests: vec![] };
                run_task(model, mode, t, &cfg, &mut log)
            } else {
                let model = ticad_agent::model::Anthropic::from_env().unwrap_or_else(|e| {
                    eprintln!("ticad bench: {e} (or use --oracle for an offline run)");
                    std::process::exit(1)
                });
                run_task(model, mode, t, &cfg, &mut log)
            };
            println!("{}", score.row());
            rows.push(score);
        }
    }
}
