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
        _ => print!("{USAGE}"),
    }
}
