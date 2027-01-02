//! ticad command-line entry point.

mod crash;
mod drc_cmd;
mod export_cmd;
mod import_cmd;

use std::path::PathBuf;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Outline};

const USAGE: &str = "\
ticad — AI-native PCB layout

USAGE:
  ticad mcp [BOARD] [--http ADDR]   serve MCP over stdio, or streamable HTTP at ADDR/mcp
  ticad info BOARD                  board summary
  ticad drc BOARD [OPTIONS]         run native DRC (--severity, --refill, --parity, --format, --output, --threads; exit 0=clean, 1=violations, 2=error)
  ticad import FILE -o BOARD [--format F] [--map FILE|k=v,...] [--drop LAYER] [--report FILE]
                                    translate another tool's board (ticad import --help)
  ticad view BOARD OUT.png [TOKENS] [X Y W H]
                                    render a view
  ticad exec BOARD SCRIPT [OUT]     run a ticad-language script (- = stdin), optionally save OUT;
                                    exit 1 when a command in it fails, and then nothing is saved
                                    (REQ_UI_235)
  ticad run BOARD COMMAND_ID [name=value ...] [--save]
                                    run any registry command without a window; --save writes the
                                    board back on success; exit 1 when the command fails
  ticad --version [--verbose]       print version (and graphics adapter, driver and API)
  --threads N                       (before the command) worker threads for the whole run
  ticad agent BOARD [--goal TEXT]   run the native Claude harness on BOARD
  ticad bench [ARGS]                AI layout benchmark; --wait-quiet [S] waits for an idle machine first
  ticad bench wait-quiet [ARGS]     wait until CPU and GPUs are idle (exit 3 = not measured)
  ticad bench scale BOARD [--threads 1,2,4,8|1..P] [--check] [--min-speedup 5] [--identity-only]
                          [--pin-physical] [--max-serial F]
                                    time DRC, zone fill, connectivity and fab output per worker
                                    count (a comma list or an inclusive range 1..P); results must
                                    match the one-thread run (timed runs wait for a quiet machine;
                                    exit 3 = not measured); --pin-physical pins each worker to its
                                    own physical core; --max-serial F (timed runs only) fails any
                                    operation whose fitted serial fraction exceeds F or any result
                                    that differs from the one-thread result
  ticad bench identity BOARD... [--corpus DIR] [--gpu ADAPTER]... [--together]
                                    run DRC, zone fill, connectivity, an autoroute and the
                                    fabrication outputs with GPU compute off and forced on and
                                    compare them byte for byte (exit 1 = a difference, or a stage
                                    did not run on the GPU); --list-adapters names the adapters
  ticad bench latency BOARD... [--gui] [--corpus DIR] [--threads N] [--queries N] [--rounds N] [--gpu NAME] [--size WxH] [--report FILE] [--out DIR] [--wait-quiet [S]]
                                    snapshot answers (probe, pick) and interactive job start while
                                    DRC and zone fill saturate the pool; with --gui, injects all
                                    input classes into the real app idle and under load (<= 5 ms on GPU);
                                    the report is the maximum (timed runs wait for a quiet machine;
                                    exit 3 = not measured; exit 1 = a bound missed); the pool defaults
                                    to the logical CPUs less two, left to the query and engine threads
  ticad bench fps BOARD [--check] [--report FILE] [--out DIR] [--gpu NAME] [--frames N]
                        [--size WxH] [--wait-quiet [S]]
                                    scripted pan and zoom tour on BOARD in the real app; reports
                                    frame times in stage-1 format; --check fails if p99 > 33.3 ms
                                    (< 30 fps) or if any tour frame redraws geometry on the UI thread
  ticad exittest views|route [ARGS] live plan exit tests (Phase 2 vision, Phase 3 full re-route)
  ticad serve PORT BOARD            persistent engine on 127.0.0.1:PORT (tl and JSON API)
  ticad send PORT < script.tl       run tl on a serve'd engine; views saved as PNG files
  ticad gui [BOARD]                 GPU user interface (reloads BOARD when it changes on disk)
  ticad gui BOARD --serve PORT      GUI that is also the serve engine: watch `ticad send` edits live
  ticad gui --attach PORT           GUI following a running `ticad serve PORT`
  ticad fab BOARD DIR [--config F]  Gerbers, drills, position file, plus the BOMs/placement lists
                                    defined in ticad.toml (examples/outputs/ has templates)
  ticad export GENERATOR BOARD [-o DIR] [key=value ...]
                                    run one output generator; `ticad export --help` lists them
  ticad job FILE [--variant V] [-o DIR]
                                    run a whole output job (<name>.ticad_job beside its board);
                                    exit 1 when a step fails
  ticad netlist BOARD NET [OUT] [--lib DIR]...
                                    update the board from a KiCad .net netlist: add missing
                                    footprints (from --lib dirs and KiCad's libraries), set pad
                                    nets, check pins against pads; saves in place without OUT
  ticad new BOARD [--layers N] [--planes In1.Cu,..] [--outline X0,Y0,X1,Y1[,rR]]
                                    create an empty board (planes: inner layers typed power)
  ticad place BOARD TABLE.csv [OUT] place footprints from a table (ref,x,y[,rot][,side])
  ticad outline BOARD X0,Y0 X1,Y1 [rR] [OUT]
                                    set the board outline to a rectangle (corner radius R)
";

/// Print to stdout, ignoring a closed pipe (`ticad ... | head` must not panic or skip a save).
macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = write!(std::io::stdout(), $($t)*);
    }};
}
macro_rules! sayln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

// Declared after the output macros, which it uses.
mod bench_identity;

fn say(s: &str) {
    say!("{s}");
}

/// Save the engine's board (to `out`, or back to the file it came from) or exit with the error.
fn save_or_exit(e: &mut Engine, out: Option<&str>) -> String {
    match e.save(out.map(std::path::Path::new)) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("ticad: save failed: {err}");
            std::process::exit(1);
        }
    }
}

fn open_with(path: &str, recover: bool, online_drc: bool) -> Engine {
    let mut e = ticad_dsl::front_end_engine();
    e.set_online_drc(online_drc);
    if let Err(err) = e.open_with_recovery(&PathBuf::from(path), recover) {
        eprintln!("ticad: {err}");
        std::process::exit(1);
    }
    for n in e.s().map(|s| s.notes.clone()).unwrap_or_default() {
        eprintln!("ticad: {n}");
    }
    e
}

fn open(path: &str, recover: bool) -> Engine {
    open_with(path, recover, true)
}

fn main() {
    crash::install();
    ticad_platform::init_locale_time();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(n) = take_threads(&mut args) {
        // Before any work: the engine's jobs are built after this, with the same limit.
        ticad_engine::set_default_threads(n);
    }
    let no_recover = {
        let before = args.len();
        args.retain(|a| a != "--no-recover");
        args.len() != before
    };
    let recover = !no_recover;
    if let Some(verbose) = parse_version_args(&args) {
        print_version(verbose);
        return;
    }
    let cmd = args.first().map(String::as_str);
    // Sessions a user works in keep the recent-projects list; batch verbs leave it alone.
    let session = match cmd {
        Some("mcp" | "serve") => true,
        Some("gui") => !args.iter().any(|a| a == "--snapshot"),
        _ => false,
    };
    if session {
        ticad_edit::commands::recent::keep_in_user_state();
    }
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
            let mut e = ticad_dsl::front_end_engine();
            if let Some(p) = args.get(1)
                && let Err(err) = e.open_with_recovery(&PathBuf::from(p), recover) {
                    eprintln!("ticad: {err}");
                    std::process::exit(1);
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
        Some("info") if args.len() >= 2 => {
            let mut e = open(&args[1], recover);
            let r = e.invoke("board.info", Params::new());
            if r.is_error {
                eprintln!("ticad: {}", r.text);
                std::process::exit(1);
            }
            say!("{}", r.text);
        }
        // Test hook, not in USAGE: crash on purpose (T5.010).
        Some("debug") if args.get(1).map(String::as_str) == Some("crash") => crash::test_hook(&args[2..]),
        // Test hook, not in USAGE: the worker-thread count of the pool (`--threads N`).
        Some("debug") if args.get(1).map(String::as_str) == Some("threads") => sayln!("{}", ticad_engine::run_in_pool(rayon::current_num_threads)),
        Some("drc") => std::process::exit(drc_cmd::run(&args[1..], recover)),
        Some("import") => std::process::exit(import_cmd::run(&args[1..])),
        Some("export") => std::process::exit(export_cmd::export(&args[1..], recover)),
        Some("job") => std::process::exit(export_cmd::job(&args[1..], recover)),
        Some("view") if args.len() >= 3 => {
            let mut e = open(&args[1], recover);
            let tokens = args.get(3).and_then(|t| t.parse().ok());
            let f: Vec<f64> = args.iter().skip(4).filter_map(|s| s.parse().ok()).collect();
            let (c, s) = if f.len() == 4 { (Some((f[0], f[1])), Some((f[2], f[3]))) } else { (None, None) };
            match e.view_simple(c, s, tokens, ticad_render::LayerFilter::Default, None) {
                Ok(r) => {
                    std::fs::write(&args[2], r.png.unwrap()).unwrap();
                    sayln!("{}", r.text);
                }
                Err(err) => {
                    eprintln!("ticad: {err}");
                    std::process::exit(1);
                }
            }
        }
        Some("exec") if args.len() >= 3 => {
            let mut e = open(&args[1], recover);
            let script = if args[2] == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).unwrap();
                s
            } else {
                std::fs::read_to_string(&args[2]).expect("script")
            };
            let res = ticad_dsl::exec_script(&mut e, &script, true);
            // As `run`: OUT is written only when every command succeeded, so a failed script never
            // leaves partial edits behind. The summary still prints.
            if res.iter().any(|r| r.reply.is_error) {
                say!("{}", ticad_dsl::summarize(&res));
                eprintln!("ticad exec: a command failed; nothing saved");
                std::process::exit(1);
            }
            // Save before printing anything, so a closed stdout can never lose the work.
            let saved = args.get(3).map(|out| save_or_exit(&mut e, Some(out)));
            say!("{}", ticad_dsl::summarize(&res));
            if let Some(m) = saved {
                sayln!("{m}");
            }
        }
        Some("run") if args.len() >= 3 => run_command(&args, recover),
        Some("agent") if args.len() >= 2 => {
            let mut e = open(&args[1], recover);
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
                sayln!("{}", e.save(Some(std::path::Path::new(&out))).unwrap());
            }
        }
        Some("bench") => bench(&args),
        Some("exittest") => { with_quiet(&args, || exittest(&args)); }
        Some("serve") if args.len() >= 3 => serve(&args[1], &args[2]),
        Some("send") if args.len() >= 2 => send(&args[1]),
        Some("netlist") if args.len() >= 3 => {
            // ticad netlist BOARD NET [OUT] [--lib DIR]...: without OUT the board is updated in place.
            let mut e = open(&args[1], recover);
            e.config_path = flag(&args, "--config").map(PathBuf::from);
            let libs: Vec<String> = args.windows(2).filter(|w| w[0] == "--lib").map(|w| w[1].clone()).collect();
            let rest: Vec<&String> = args.iter().enumerate().filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && (args[i - 1] == "--lib" || args[i - 1] == "--config"))).map(|(_, a)| a).collect();
            let r = e.invoke("netlist.import", Params::new().text("path", &args[2]).text("libs", &libs.join(",")));
            if r.is_error {
                eprintln!("ticad netlist: {}", r.text);
                std::process::exit(1);
            }
            let saved = save_or_exit(&mut e, rest.get(3).map(|s| s.as_str()));
            sayln!("{}", r.text);
            sayln!("{saved}");
        }
        Some("new") if args.len() >= 2 => {
            // ticad new BOARD [--layers N] [--planes In1.Cu,In2.Cu] [--outline X0,Y0,X1,Y1[,rR]]
            let layers: usize = flag(&args, "--layers").and_then(|n| n.parse().ok()).unwrap_or(2);
            let planes: Vec<String> = flag(&args, "--planes").map(|p| p.split(',').map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
            let outline = flag(&args, "--outline").map(|o| {
                let parts: Vec<&str> = o.split(',').collect();
                let mut spec: Vec<String> = Vec::new();
                if parts.len() >= 4 {
                    spec.push(format!("{},{}", parts[0], parts[1]));
                    spec.push(format!("{},{}", parts[2], parts[3]));
                }
                if let Some(r) = parts.get(4) {
                    spec.push(r.to_string());
                }
                let refs: Vec<&str> = spec.iter().map(String::as_str).collect();
                ticad_dsl::parse_outline(&refs).unwrap_or_else(|m| {
                    eprintln!("ticad new: --outline X0,Y0,X1,Y1[,rR]: {m}");
                    std::process::exit(2);
                })
            });
            // The outline is a rectangle here, so its text is the `board.new` form `x0,y0,x1,y1,rR`.
            let mut params = Params::new().text("path", &args[1]).text("layers", &layers.to_string()).text("planes", &planes.join(","));
            if let Some(Outline::Rect { x0, y0, x1, y1, r }) = outline {
                params = params.text("outline", &format!("{x0},{y0},{x1},{y1},r{r}"));
            }
            let mut e = ticad_dsl::front_end_engine();
            let r = e.invoke("board.new", params);
            if r.is_error {
                eprintln!("ticad new: {}", r.text);
                std::process::exit(1);
            }
            sayln!("{}", r.text);
        }
        Some("place") if args.len() >= 3 => {
            let mut e = open(&args[1], recover);
            let r = e.invoke("place.table", Params::new().text("path", &args[2]));
            if r.is_error {
                eprintln!("ticad place: {}", r.text);
                std::process::exit(1);
            }
            let saved = save_or_exit(&mut e, args.get(3).map(String::as_str));
            sayln!("{}\n{saved}", r.text);
        }
        Some("outline") if args.len() >= 4 => {
            // ticad outline BOARD X0,Y0 X1,Y1 [rR] [OUT]   |   ticad outline BOARD poly X,Y ... [--out OUT]
            let mut e = open(&args[1], recover);
            let out = flag(&args, "--out").or_else(|| args.last().filter(|a| a.ends_with(".kicad_pcb") && *a != &args[1]).cloned());
            let spec: Vec<&str> = args[2..].iter().filter(|a| !a.ends_with(".kicad_pcb") && *a != "--out").map(String::as_str).collect();
            let o = ticad_dsl::parse_outline(&spec).unwrap_or_else(|m| {
                eprintln!("ticad outline: {m}");
                std::process::exit(1);
            });
            // The registry takes the outline as text: `rect` with `radius`, or `points` as `x,y x,y ...`.
            let params = match o {
                Outline::Rect { x0, y0, x1, y1, r } => Params::new().text("rect", &format!("{x0},{y0},{x1},{y1}")).text("radius", &r.to_string()),
                Outline::Poly(pts) => Params::new().text("points", &pts.iter().map(|(x, y)| format!("{x},{y}")).collect::<Vec<_>>().join(" ")),
            };
            let r = e.invoke("board.outline", params);
            if r.is_error {
                eprintln!("ticad outline: {}", r.text);
                std::process::exit(1);
            }
            let saved = save_or_exit(&mut e, out.as_deref());
            sayln!("{}\n{saved}", r.text);
        }
        Some("fab") if args.len() >= 3 => {
            // ticad fab BOARD DIR [--config ticad.toml]
            let mut e = open(&args[1], recover);
            e.config_path = flag(&args, "--config").map(PathBuf::from);
            let r = e.invoke("fab.export", Params::new().text("path", &args[2]));
            if r.is_error {
                eprintln!("ticad fab: {}", r.text);
                std::process::exit(1);
            }
            sayln!("{}", r.text);
        }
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
            // ticad gui [BOARD] [--serve PORT] [--attach PORT] [--headless] [--no-watch] [--no-recover] [--latency-report FILE] [--latency-overlay]
            let headless = args.iter().any(|a| a == "--headless");
            let board = args.iter().enumerate().skip(1).find(|(i, a)| !a.starts_with("--") && !matches!(args[i - 1].as_str(), "--serve" | "--attach" | "--latency-report")).map(|(_, a)| PathBuf::from(a));
            let live = ticad_ui::Live { serve: flag(&args, "--serve"), attach: flag(&args, "--attach"), watch: !args.iter().any(|a| a == "--no-watch"), latency_report: flag(&args, "--latency-report").map(PathBuf::from), latency_overlay: args.iter().any(|a| a == "--latency-overlay"), no_recover, reopen_recovered: true, state_dir: None };
            if live.attach.is_none() && board.is_none() && live.serve.is_some() {
                eprintln!("ticad gui --serve needs a BOARD");
                std::process::exit(1);
            }
            let res = if headless {
                ticad_ui::run_headless_live(board, live)
            } else {
                ticad_ui::run_live(board, live)
            };
            if let Err(err) = res {
                eprintln!("ticad gui: {err}");
                std::process::exit(1);
            }
        }
        _ => say!("{USAGE}"),
    }
}

/// The global `--threads N` option: it stands before the command and is removed from the arguments.
/// Only a leading `--threads` is ours; later ones belong to the command (`bench scale --threads
/// 1,2,4,8` is its own list). A value that is not a positive integer is a usage error.
fn take_threads(args: &mut Vec<String>) -> Option<usize> {
    if args.first().map(String::as_str) != Some("--threads") {
        return None;
    }
    let n = args.get(1).and_then(|v| v.parse::<usize>().ok()).filter(|&n| n >= 1);
    let Some(n) = n else {
        eprintln!("ticad: --threads needs a positive number of threads");
        std::process::exit(2)
    };
    args.drain(0..2);
    Some(n)
}

/// ticad run BOARD COMMAND_ID [name=value ...] [--save] (REQ_UI_235): any registry command, by ID
/// or alias, without a window. The board is saved only when the command succeeds.
fn run_command(args: &[String], recover: bool) {
    let save = args.iter().skip(3).any(|a| a == "--save");
    let mut params = Params::new();
    for a in args.iter().skip(3).map(String::as_str).filter(|a| *a != "--save") {
        match a.split_once('=') {
            Some((name, value)) if !name.is_empty() => params = params.text(name, value),
            _ => {
                eprintln!("ticad run: `{a}` is not name=value");
                std::process::exit(2)
            }
        }
    }
    let mut e = open(&args[1], recover);
    // Only the recent-list commands work on the user's list. It is attached after BOARD is open:
    // `run` is a batch verb, and recording BOARD would make it entry 1 of the list it is asked about.
    // Other `project.*` commands edit BOARD, and saving with the list attached would record it.
    if let Some(dir) = ticad_edit::commands::recent::user_state_dir()
        && let Some(d) = e.dispatcher()
        && let Some(reg) = d.as_any().downcast_ref::<ticad_edit::Registry>()
        && reg.get(&args[2]).is_some_and(|c| matches!(c.id.as_ref(), "project.recent" | "project.open_recent" | "project.clear_recent"))
    {
        reg.recent().attach(&dir);
    }
    let r = e.invoke(&args[2], params);
    if r.is_error {
        eprintln!("ticad run: {}", r.text);
        std::process::exit(1);
    }
    if !r.text.is_empty() {
        sayln!("{}", r.text);
    }
    if save {
        let saved = save_or_exit(&mut e, None);
        sayln!("{saved}");
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

/// ticad bench refboard OUT [--components N --tracks N --layers N --seed S]
fn bench_refboard(args: &[String]) {
    let Some(out) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: ticad bench refboard OUT [--components N --tracks N --layers N --seed S]");
        std::process::exit(2)
    };
    let mut spec = ticad_agent::refboard::RefSpec::default();
    // A flag that is present must parse; anything else is a usage error.
    fn num<T: std::str::FromStr>(args: &[String], name: &str, d: T) -> T {
        match flag(args, name) {
            None => d,
            Some(v) => v.parse().unwrap_or_else(|_| {
                eprintln!("ticad bench refboard: {name}: not a valid number: {v}");
                std::process::exit(2)
            }),
        }
    }
    spec.components = num(args, "--components", spec.components);
    spec.tracks = num(args, "--tracks", spec.tracks);
    spec.layers = num(args, "--layers", spec.layers);
    spec.seed = num(args, "--seed", spec.seed);
    if !(2..=ticad_agent::refboard::MAX_LAYERS).contains(&spec.layers) {
        eprintln!("ticad bench refboard: --layers must be 2 to {} (the board model's copper layer limit)", ticad_agent::refboard::MAX_LAYERS);
        std::process::exit(2)
    }
    if let Err(e) = ticad_agent::refboard::write(&spec, std::path::Path::new(out)) {
        eprintln!("ticad bench refboard: {out}: {e}");
        std::process::exit(1)
    }
    sayln!("wrote {out}: {} components, {} tracks, {} layers, seed {}", spec.components, spec.tracks, spec.layers, spec.seed);
}

/// ticad bench scale BOARD [--threads 1,2,4,8] [--check] [--min-speedup 5] [--identity-only] [--wait-quiet [S]]
/// Timed runs wait for a quiet machine and repeat a void run (see `with_quiet`); identity-only
/// runs never wait.
fn bench_scale(args: &[String]) {
    let Some(board) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: ticad bench scale BOARD [--threads 1,2,4,8] [--check] [--min-speedup 5] [--identity-only]");
        std::process::exit(2)
    };
    let threads: Vec<usize> = match flag(args, "--threads") {
        None => vec![1, 2, 4, 8],
        Some(list) => ticad_agent::scale::parse_threads(&list).unwrap_or_else(|| {
            eprintln!("ticad bench scale: --threads: not a list or range of thread counts: {list}");
            std::process::exit(2)
        }),
    };
    let min_speedup = num_flag(args, "--min-speedup").unwrap_or_else(|e| {
        eprintln!("ticad bench scale: {e}");
        std::process::exit(2)
    });
    let min_speedup = min_speedup.unwrap_or(5.0);
    let timed = !args.iter().any(|a| a == "--identity-only");
    let check = args.iter().any(|a| a == "--check");
    let mut wait_args = args.to_vec();
    if timed && !wait_args.iter().any(|a| a == "--wait-quiet") {
        wait_args.push("--wait-quiet".into());
    }
    let max_serial = num_flag(args, "--max-serial").unwrap_or_else(|e| {
        eprintln!("ticad bench scale: {e}");
        std::process::exit(2)
    });
    if max_serial.is_some() && !timed {
        // An identity-only run has no times, so there is no serial fraction to check (T1.153).
        eprintln!("ticad bench scale: --max-serial needs a timed run; it cannot be used with --identity-only");
        std::process::exit(2)
    }
    let pin = args.iter().any(|a| a == "--pin-physical");
    let physical = ticad_agent::scale::physical_cpus();
    let result = std::cell::RefCell::new(None);
    let measure = || match ticad_agent::scale::measure_with(std::path::Path::new(board), &threads, timed, pin) {
        Ok(r) => *result.borrow_mut() = Some(r),
        Err(e) => {
            eprintln!("ticad bench scale: {e}");
            std::process::exit(1)
        }
    };
    let load = if timed {
        with_quiet(&wait_args, measure)
    } else {
        measure();
        None
    };
    let Some(report) = result.into_inner() else { std::process::exit(1) };
    if let Some(load) = load {
        sayln!("{load}");
    }
    sayln!("physical cores {} (logical {}); workers pinned: {}", physical.len(), report.cores, if pin { "one physical core each" } else { "no" });
    say!("{}", report.to_text());
    if timed {
        say!("{}", report.fit_text());
    }
    if check
        && let Err(e) = report.check(min_speedup) {
            eprintln!("ticad bench scale: {e}");
            std::process::exit(1)
        }
    if let Some(max) = max_serial
        && let Err(e) = report.check_serial(max) {
            eprintln!("ticad bench scale: {e}");
            std::process::exit(1)
        }
}

fn collect_pcb_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_pcb_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("kicad_pcb") {
            out.push(path);
        }
    }
}

fn parse_bench_latency_args(args: &[String]) -> (Vec<std::path::PathBuf>, Vec<String>) {
    let mut boards: Vec<std::path::PathBuf> = Vec::new();
    let mut wait_args = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if matches!(
            a.as_str(),
            "--report" | "--gpu" | "--size" | "--rounds" | "--corpus"
        ) {
            i += 2;
            continue;
        }
        if a == "--gui" {
            i += 1;
            continue;
        }
        if matches!(
            a.as_str(),
            "--threads"
                | "--queries"
                | "--out"
                | "--quiet-cpu"
                | "--quiet-gpu"
                | "--quiet-run-queue"
                | "--quiet-span"
                | "--settle"
                | "--quiet-attempts"
                | "--quiet-interval"
        ) {
            wait_args.push(a.clone());
            if let Some(v) = args.get(i + 1) {
                wait_args.push(v.clone());
            }
            i += 2;
            continue;
        }
        if a == "--wait-quiet" {
            wait_args.push(a.clone());
            if let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")) {
                wait_args.push(v.clone());
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if a.starts_with("--") {
            wait_args.push(a.clone());
            i += 1;
            continue;
        }
        boards.push(std::path::PathBuf::from(a));
        i += 1;
    }
    (boards, wait_args)
}

/// ticad bench latency BOARD... [--gui] [--corpus DIR] [--threads N] [--queries N] [--rounds N] [--gpu NAME] [--size WxH] [--report FILE] [--out DIR] [--wait-quiet [S]]
/// Always timed: waits for a quiet machine and repeats a void run (see `with_quiet`). The report
/// (`ticad-report 1 latency`) goes to FILE, or to stdout; the summary goes to stdout after it.
/// `--out DIR` receives `quiet.json`; without it the samples go to stderr.
fn bench_latency(args: &[String]) {
    let gui = args.iter().any(|a| a == "--gui");
    let (mut boards, mut wait_args) = parse_bench_latency_args(args);
    if let Some(corpus_dir) = flag(args, "--corpus") {
        let mut corpus_boards = Vec::new();
        collect_pcb_files(std::path::Path::new(&corpus_dir), &mut corpus_boards);
        corpus_boards.sort();
        boards.extend(corpus_boards);
    }
    if boards.is_empty() {
        eprintln!("usage: ticad bench latency BOARD... [--gui] [--corpus DIR] [--threads N] [--queries N] [--rounds N] [--gpu NAME] [--size WxH] [--report FILE] [--out DIR] [--wait-quiet [S]]");
        std::process::exit(2)
    }
    let count = |name: &str, default: usize| -> usize {
        num_flag(args, name)
            .unwrap_or_else(|e| {
                eprintln!("ticad bench latency: {e}");
                std::process::exit(2)
            })
            .map_or(default, |v| (v as usize).max(1))
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    // The default leaves CPUs for the threads outside the pool (see `LATENCY_RESERVED_CPUS`).
    let threads = count("--threads", ticad_agent::scale::latency_threads(cores));
    let queries = count("--queries", 200);
    let rounds = count("--rounds", 3);
    let prefer_adapter = flag(args, "--gpu").or_else(|| std::env::var("TICAD_GPU").ok());
    let size = match flag(args, "--size") {
        Some(s) => {
            let Some((w, h)) = s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))) else {
                eprintln!("ticad bench latency: --size: expected WxH, got `{s}`");
                std::process::exit(2)
            };
            [w, h]
        }
        None => [1280, 720],
    };
    if !wait_args.iter().any(|a| a == "--wait-quiet") {
        wait_args.push("--wait-quiet".into());
    }
    if gui {
        let cfg = ticad_ui::latency::GuiLatencyConfig {
            size,
            prefer_adapter,
            threads,
            rounds,
        };
        let (runs, _) = with_quiet_checked(&wait_args, || {
            let mut batch = Vec::with_capacity(boards.len());
            for board in &boards {
                match ticad_ui::latency::run_gui_latency(Some(board), &cfg) {
                    Ok(r) => batch.push(r),
                    Err(e) => {
                        eprintln!("ticad bench latency: {}: {e}", board.display());
                        std::process::exit(1)
                    }
                }
            }
            let ok = gui_latency_bounds_ok(&batch);
            (batch, ok)
        });
        let Some(combined) = combine_gui_latency_runs(&runs) else {
            std::process::exit(1)
        };
        let text = combined.to_report_text();
        match flag(args, "--report") {
            Some(out) => {
                if let Err(e) = std::fs::write(&out, &text) {
                    eprintln!("ticad bench latency: {out}: {e}");
                    std::process::exit(1)
                }
            }
            None => say!("{text}"),
        }
        for r in &runs {
            sayln!("{}", r.summary());
            if let Err(e) = r.check().and_then(|()| r.check_ui_thread_1ms()) {
                eprintln!("ticad bench latency: {} bound missed: {e}", r.board);
                std::process::exit(1)
            }
        }
        if runs.len() > 1 {
            sayln!("{}", combined.summary());
            if let Err(e) = combined.check().and_then(|()| combined.check_ui_thread_1ms()) {
                eprintln!("ticad bench latency: combined bound missed: {e}");
                std::process::exit(1)
            }
        }
        return;
    }
    let board = &boards[0];
    let (run, _) = with_quiet_checked(&wait_args, || match ticad_agent::scale::measure_latency(board, threads, queries) {
        Ok(r) => {
            let ok = r.check().is_ok();
            (r, ok)
        }
        Err(e) => {
            eprintln!("ticad bench latency: {e}");
            std::process::exit(1)
        }
    });
    let text = run.loaded.to_text();
    match flag(args, "--report") {
        Some(out) => {
            if let Err(e) = std::fs::write(&out, &text) {
                eprintln!("ticad bench latency: {out}: {e}");
                std::process::exit(1)
            }
        }
        None => say!("{text}"),
    }
    say!("{}", run.summary());
    // The bench is the judge of the absolute bounds (T1.158); a failed bound exits nonzero.
    if let Err(e) = run.check() {
        eprintln!("ticad bench latency: bound missed: {e}");
        std::process::exit(1)
    }
}

/// ticad bench fps BOARD [--check] [--report FILE] [--out DIR] [--gpu NAME] [--frames N] [--size WxH] [--wait-quiet [S]]
fn bench_fps(args: &[String]) {
    let Some(board) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: ticad bench fps BOARD [--check] [--report FILE] [--out DIR] [--gpu NAME] [--frames N] [--size WxH] [--wait-quiet [S]]");
        std::process::exit(2)
    };
    let check = args.iter().any(|a| a == "--check");
    let prefer_adapter = flag(args, "--gpu").or_else(|| std::env::var("TICAD_GPU").ok());
    let frames = num_flag(args, "--frames")
        .unwrap_or_else(|e| {
            eprintln!("ticad bench fps: {e}");
            std::process::exit(2)
        })
        .map_or(60usize, |v| (v as usize).max(2));
    let pan_frames = frames / 2;
    let zoom_frames = frames - pan_frames;
    let size = match flag(args, "--size") {
        Some(s) => {
            let Some((w, h)) = s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))) else {
                eprintln!("ticad bench fps: --size: expected WxH, got `{s}`");
                std::process::exit(2)
            };
            [w, h]
        }
        None => [1280, 720],
    };

    let mut wait_args = vec![];
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].as_str(), "--report" | "--gpu" | "--frames" | "--size") {
            i += 2;
            continue;
        }
        if args[i] == "--check" {
            i += 1;
            continue;
        }
        wait_args.push(args[i].clone());
        i += 1;
    }

    if !wait_args.iter().any(|a| a == "--wait-quiet") {
        wait_args.push("--wait-quiet".into());
    }

    let cfg = ticad_ui::fps::FpsConfig {
        size,
        pan_frames,
        zoom_frames,
        prefer_adapter,
        capture_keyframes: false,
        ..ticad_ui::fps::FpsConfig::default()
    };
    let (res, quiet_summary) = with_quiet_checked(&wait_args, || match ticad_ui::fps::run_tour(std::path::Path::new(board), &cfg) {
        Ok(r) => {
            let ok = !check || r.report.check().and_then(|()| r.report.check_reference_size()).is_ok();
            (r, ok)
        }
        Err(e) => {
            eprintln!("ticad bench fps: {e}");
            std::process::exit(1)
        }
    });
    let text = res.report.to_text();
    match flag(args, "--report") {
        Some(out) => {
            if let Err(e) = std::fs::write(&out, &text) {
                eprintln!("ticad bench fps: {out}: {e}");
                std::process::exit(1)
            }
        }
        None => say!("{text}"),
    }
    sayln!("{}", res.report.summary());
    if let Some(q) = quiet_summary {
        sayln!("quiet: {q}");
    }
    if check && let Err(e) = res.report.check().and_then(|()| res.report.check_reference_size()) {
        eprintln!("ticad bench fps: check failed: {e}");
        std::process::exit(1)
    }
}

/// A numeric flag: absent is `Ok(None)`; a missing or unparseable value is an error, because the
/// thresholds are recorded settings.
fn num_flag(args: &[String], name: &str) -> Result<Option<f64>, String> {
    let Some(i) = args.iter().position(|a| a == name) else { return Ok(None) };
    match args.get(i + 1).map(|v| v.parse::<f64>()) {
        Some(Ok(v)) if v.is_finite() && v >= 0.0 => Ok(Some(v)),
        Some(_) => Err(format!("{name}: `{}` is not a non-negative number", args[i + 1])),
        None => Err(format!("{name} needs a value")),
    }
}

/// Quiet-machine settings from `--wait-quiet [TIMEOUT_S] --quiet-cpu PCT --quiet-gpu PCT
/// --quiet-run-queue N --quiet-span S --settle S --require-gpu`. A bad value is an error.
fn quiet_spec(args: &[String]) -> Result<ticad_agent::quiet::QuietSpec, String> {
    let secs = |v: f64| std::time::Duration::from_secs_f64(v);
    let mut q = ticad_agent::quiet::QuietSpec::default();
    if let Some(v) = num_flag(args, "--quiet-cpu")? {
        q.cpu_busy_max = v / 100.0;
    }
    if let Some(v) = num_flag(args, "--quiet-gpu")? {
        q.gpu_util_max = v;
    }
    if let Some(v) = num_flag(args, "--quiet-run-queue")? {
        // The queue is a count of threads; the limit is recorded in quiet.json with the samples.
        q.run_queue_max = v as u32;
    }
    if let Some(v) = num_flag(args, "--quiet-span")? {
        q.span = secs(v);
    }
    if let Some(v) = num_flag(args, "--settle")? {
        q.settle = secs(v);
    }
    // `--wait-quiet` takes an optional timeout; the value is the next argument unless that is a flag.
    if let Some(i) = args.iter().position(|a| a == "--wait-quiet")
        && let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")) {
            match v.parse::<f64>() {
                Ok(t) if t.is_finite() && t >= 0.0 => q.timeout = secs(t),
                _ => return Err(format!("--wait-quiet: `{v}` is not a timeout in seconds")),
            }
        }
    q.require_gpu = args.iter().any(|a| a == "--require-gpu");
    Ok(q)
}

fn quiet_spec_or_exit(args: &[String]) -> ticad_agent::quiet::QuietSpec {
    quiet_spec(args).unwrap_or_else(|e| {
        eprintln!("ticad: {e}");
        std::process::exit(2)
    })
}

/// Writes `quiet.json` in `--out` (when given). A write error is an error, not ignored. With no
/// `--out` the report goes to stderr so the samples are never lost.
fn write_quiet(args: &[String], report: &ticad_agent::quiet::Json) {
    match flag(args, "--out") {
        Some(d) => {
            let res = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(PathBuf::from(&d).join("quiet.json"), report.to_string()));
            if let Err(e) = res {
                eprintln!("ticad: cannot write {d}/quiet.json: {e}");
                std::process::exit(1);
            }
        }
        None => eprintln!("ticad: quiet report: {report}"),
    }
}

fn not_measured(args: &[String], report: ticad_agent::quiet::Json, why: &str) -> ! {
    eprintln!("ticad: {why}: NOT MEASURED");
    write_quiet(args, &report);
    std::process::exit(3)
}

/// ticad bench wait-quiet [--wait-quiet [S]] [--quiet-cpu PCT] [--quiet-gpu PCT] [--quiet-run-queue N] [--settle S] [--require-gpu] [--out DIR]
fn bench_wait_quiet(args: &[String]) {
    let out = ticad_agent::quiet::wait(&quiet_spec_or_exit(args));
    if !out.is_quiet() {
        not_measured(args, out.to_json(), "machine not quiet within the timeout");
    }
    let report = out.to_json();
    write_quiet(args, &report);
    sayln!("quiet after {} s", report["waited_s"]);
}

/// Most guarded attempts before the run is reported as not measured.
const QUIET_ATTEMPTS: u32 = 3;

fn combine_gui_latency_runs(
    runs: &[ticad_ui::latency::GuiLatencyResult],
) -> Option<ticad_ui::latency::GuiLatencyResult> {
    let first = runs.first()?;
    if runs.len() == 1 {
        return Some(first.clone());
    }
    let mut combined_idle = first.idle.clone();
    let mut combined_loaded = first.loaded.clone();
    let mut combined_all = first.combined.clone();
    let mut max_timings = first.max_frame_timings;
    for r in runs.iter().skip(1) {
        combined_idle = ticad_ui::latency::GuiLatencyResult::merge_reports(&combined_idle, &r.idle);
        combined_loaded = ticad_ui::latency::GuiLatencyResult::merge_reports(&combined_loaded, &r.loaded);
        combined_all = ticad_ui::latency::GuiLatencyResult::merge_reports(&combined_all, &r.combined);
        max_timings = ticad_ui::latency::FrameTimings::max_of(max_timings, r.max_frame_timings);
    }
    Some(ticad_ui::latency::GuiLatencyResult {
        board: format!("{} boards (max)", runs.len()),
        adapter: first.adapter.clone(),
        kind: first.kind,
        idle: combined_idle,
        loaded: combined_loaded,
        combined: combined_all,
        max_frame_timings: max_timings,
        classes_covered: first.classes_covered.clone(),
        load_tasks_completed: runs.iter().map(|r| r.load_tasks_completed).min().unwrap_or(0),
        load_tasks_overlapped: runs.iter().map(|r| r.load_tasks_overlapped).min().unwrap_or(0),
    })
}

fn gui_latency_bounds_ok(runs: &[ticad_ui::latency::GuiLatencyResult]) -> bool {
    let Some(combined) = combine_gui_latency_runs(runs) else {
        return false;
    };
    if !runs.iter().all(|r| r.check().and_then(|()| r.check_ui_thread_1ms()).is_ok()) {
        return false;
    }
    if runs.len() > 1 && combined.check().and_then(|()| combined.check_ui_thread_1ms()).is_err() {
        return false;
    }
    true
}

/// Runs `f` after a quiet wait when `--wait-quiet [TIMEOUT]` is given, guarded by load sampling.
fn with_quiet(args: &[String], mut f: impl FnMut()) -> Option<String> {
    with_quiet_checked(args, || {
        f();
        ((), true)
    })
    .1
}

fn with_quiet_checked<T>(args: &[String], mut f: impl FnMut() -> (T, bool)) -> (T, Option<String>) {
    if !args.iter().any(|a| a == "--wait-quiet") {
        let (v, _) = f();
        return (v, None);
    }
    let spec = quiet_spec_or_exit(args);
    let max_attempts = num_flag(args, "--quiet-attempts").unwrap_or_else(|e| {
        eprintln!("ticad: {e}");
        std::process::exit(2)
    });
    let max_attempts = max_attempts.map_or(QUIET_ATTEMPTS, |n| n as u32).max(1);
    match ticad_agent::quiet::run_with_quiet(&spec, max_attempts, f) {
        ticad_agent::quiet::RetryOutcome::Measured { value, summary, report, .. } => {
            write_quiet(args, &report);
            (value, Some(summary))
        }
        ticad_agent::quiet::RetryOutcome::NotMeasured { report, reason } => {
            not_measured(args, report, &reason)
        }
    }
}

/// ticad bench [--corpus DIR] [--nets N] [--modes native,tools] [--oracle] [--model M] [--auto] [--stop-on-query] [--out DIR] [--repeat N]
fn bench(args: &[String]) {
    if args.get(1).map(String::as_str) == Some("wait-quiet") {
        return bench_wait_quiet(args);
    }
    // Scale runs take their own quiet-machine wait (only when timed).
    if args.get(1).map(String::as_str) == Some("scale") {
        return bench_scale(&args[2..]);
    }
    if args.get(1).map(String::as_str) == Some("latency") {
        return bench_latency(&args[2..]);
    }
    if args.get(1).map(String::as_str) == Some("fps") {
        return bench_fps(&args[2..]);
    }
    // Identity runs time nothing, so they never wait for a quiet machine.
    if args.get(1).map(String::as_str) == Some("identity") {
        std::process::exit(bench_identity::run(&args[2..]));
    }
    with_quiet(args, || bench_run(args));
}

fn bench_run(args: &[String]) {
    use ticad_agent::bench::*;
    if args.get(1).map(String::as_str) == Some("refboard") {
        return bench_refboard(&args[2..]);
    }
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
            sayln!("{}", score.row());
            rows.push(score);
        }
    }
    }
    say!("\n{}", summary(&rows));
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
            say!("{}", r.report);
            let u = &r.stats.usage;
            sayln!(
                "phase 2 vision test: {}/{} pads reported, max error {:.3} mm (target < 0.1) | turns {} images {} | tokens in {} cache_w {} cache_r {} out {} => {}",
                r.found, r.asked, r.max_err_mm, r.stats.turns, r.stats.images, u.input, u.cache_write, u.cache_read, u.output,
                if r.found == r.asked && r.max_err_mm < 0.1 { "PASS" } else { "FAIL" }
            );
        }
        Some("route") => {
            let board = PathBuf::from(flag(args, "--board").unwrap_or_else(|| "corpus/boards/ecc83/ecc83-pp.kicad_pcb".into()));
            let out = PathBuf::from(flag(args, "--out").unwrap_or_else(|| "bench/exittest-route".into()));
            let r = exittest::route(model, &board, &out, &cfg, &mut log);
            sayln!("{}", r.report);
            let u = &r.stats.usage;
            sayln!(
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
/// The same port takes the JSON encoding of the API (`ticad_api`), which needs the session token.
fn serve(port: &str, board: &str) {
    // The board lives on its commit thread; each request is answered through the handle.
    let h = std::sync::Arc::new(ticad_engine::handle::EngineHandle::spawn(open(board, true)));
    let listener = match std::net::TcpListener::bind(format!("127.0.0.1:{port}")) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("ticad serve: 127.0.0.1:{port}: {err}");
            std::process::exit(1);
        }
    };
    let actual_port = listener
        .local_addr()
        .map(|a| a.port().to_string())
        .unwrap_or_else(|_| port.to_owned());
    let st = std::sync::Arc::new(ticad_dsl::serve::ServeState::new(&actual_port));
    eprintln!("ticad serve: {board} on 127.0.0.1:{actual_port}  (watch it live: ticad gui --attach {actual_port})");
    let token = match std::env::var("TICAD_API_TOKEN").ok().filter(|t| !t.is_empty()) {
        Some(t) => t,
        None => match ticad_api::session_token() {
            Ok(t) => {
                eprintln!("ticad serve: API token {t}");
                t
            }
            Err(err) => {
                eprintln!("ticad serve: no API token: {err}");
                std::process::exit(1);
            }
        },
    };
    if let Err(err) = ticad_api::serve(listener, h, st, token) {
        eprintln!("ticad serve: 127.0.0.1:{actual_port}: {err}");
        std::process::exit(1);
    }
}

fn send(port: &str) {
    let mut text = String::new();
    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
        std::process::exit(1);
    }
    match ticad_dsl::serve::request(port, &text) {
        Ok(out) => say(&out),
        Err(err) => {
            eprintln!("ticad send: 127.0.0.1:{port}: {err} (is ticad serve or ticad gui --serve running?)");
            std::process::exit(1);
        }
    }
}

fn parse_version_args(args: &[String]) -> Option<bool> {
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        let verbose = args[1..].iter().any(|a| a == "--verbose" || a == "-v");
        Some(verbose)
    } else {
        None
    }
}

fn format_version(verbose: bool) -> String {
    if verbose {
        // The block the bug report carries; it starts with "ticad <version>".
        return ticad_dsl::front_end_engine().invoke("help.version_info", Params::new()).text;
    }
    format!("ticad {}", env!("CARGO_PKG_VERSION"))
}

fn print_version(verbose: bool) {
    sayln!("{}", format_version(verbose));
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn version_verbose_reports_adapter_driver_api() {
        let short = format_version(false);
        assert!(short.starts_with("ticad "));
        assert!(!short.contains("gpu:"));

        let long = format_version(true);
        assert!(long.starts_with("ticad "));
        assert!(long.contains("gpu:"), "{long}");
        if !long.contains("unavailable") {
            assert!(long.contains("driver:"), "{long}");
            assert!(long.contains("api:"), "{long}");
        }
    }

    #[test]
    fn version_flag_only_matches_first_arg() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(parse_version_args(&s(&["--version"])), Some(false));
        assert_eq!(parse_version_args(&s(&["-V"])), Some(false));
        assert_eq!(parse_version_args(&s(&["--version", "--verbose"])), Some(true));
        assert_eq!(parse_version_args(&s(&["-V", "-v"])), Some(true));
        assert_eq!(parse_version_args(&s(&["run", "board.kicad_pcb", "cmd", "--version"])), None);
        assert_eq!(parse_version_args(&s(&["run", "board.kicad_pcb", "-V"])), None);
    }

    #[test]
    fn bench_latency_forwards_quiet_flags() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let args = s(&[
            "board.kicad_pcb",
            "--gui",
            "--corpus",
            "corpus/boards",
            "--gpu",
            "RTX 4070",
            "--wait-quiet",
            "300",
            "--quiet-run-queue",
            "4",
            "--quiet-span",
            "3",
            "--quiet-cpu",
            "15",
            "--quiet-gpu",
            "20",
            "--settle",
            "20",
            "--quiet-attempts",
            "5",
            "--out",
            "/tmp/out",
            "--require-gpu",
        ]);
        let (boards, wait_args) = parse_bench_latency_args(&args);
        assert_eq!(boards, vec![std::path::PathBuf::from("board.kicad_pcb")]);
        assert!(wait_args.windows(2).any(|w| w == ["--quiet-run-queue", "4"]));
        assert!(wait_args.windows(2).any(|w| w == ["--quiet-span", "3"]));
        assert!(wait_args.windows(2).any(|w| w == ["--wait-quiet", "300"]));
        assert!(wait_args.windows(2).any(|w| w == ["--out", "/tmp/out"]));
        assert!(wait_args.iter().any(|a| a == "--require-gpu"));

        let spec = quiet_spec(&wait_args).expect("quiet_spec parses forwarded flags");
        assert_eq!(spec.run_queue_max, 4);
        assert_eq!(spec.span, std::time::Duration::from_secs(3));
        assert_eq!(spec.timeout, std::time::Duration::from_secs(300));
        assert!(spec.require_gpu);
    }
}
