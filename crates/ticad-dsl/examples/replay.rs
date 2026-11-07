//! Replay a recorded tl session and render a frame after every executed line.
//!
//! Usage: replay BOARD SCRIPT OUTDIR CX,CY WxH [TOKENS]
//!
//! SCRIPT holds the text of each call the agent made, separated by lines reading `#@@CALL`.
//! An optional `#@@MODE` line sets when a call stops: `stop` (default, like `ticad serve`: at
//! the first line that needs attention), `batch` (only at a rejected or failed line, like the
//! streaming harness) or `all` (never: every tool call in a request runs). Frames go to OUTDIR/NNNNN.png, with one row per frame in
//! OUTDIR/frames.tsv: frame, call, outcome, line.

use std::fmt::Write as _;
use ticad_engine::Engine;
use ticad_render::LayerFilter;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 6 {
        eprintln!("usage: replay BOARD SCRIPT OUTDIR CX,CY WxH [TOKENS]");
        std::process::exit(2);
    }
    let (board, script, out) = (&a[1], &a[2], std::path::Path::new(&a[3]));
    let c: Vec<f64> = a[4].split(',').map(|v| v.parse().unwrap()).collect();
    let s: Vec<f64> = a[5].split('x').map(|v| v.parse().unwrap()).collect();
    let tokens: u32 = a.get(6).and_then(|t| t.parse().ok()).unwrap_or(1500);
    std::fs::create_dir_all(out).unwrap();

    let mut e = Engine::new();
    e.open(std::path::Path::new(board)).expect("open board");
    let mut frame = 0usize;
    let mut tsv = String::from("frame\tcall\toutcome\tline\n");
    let mut snap = |e: &mut Engine, call: usize, outcome: &str, line: &str, tsv: &mut String| {
        let r = e.view_simple(Some((c[0], c[1])), Some((s[0], s[1])), Some(tokens), LayerFilter::Default, None).expect("render");
        std::fs::write(out.join(format!("{frame:05}.png")), r.png.expect("png")).unwrap();
        let _ = writeln!(tsv, "{frame}\t{call}\t{outcome}\t{}", line.replace('\t', " "));
        frame += 1;
    };
    snap(&mut e, 0, "start", "", &mut tsv);

    let text = std::fs::read_to_string(script).expect("script");
    let mode = text.lines().find_map(|l| l.strip_prefix("#@@MODE ")).unwrap_or("stop").trim().to_owned();
    let calls: Vec<&str> = text.split("#@@CALL\n").skip(1).filter(|c| !c.trim().is_empty()).collect();
    let mut rejects = 0;
    for (i, call) in calls.iter().enumerate() {
        for line in call.lines() {
            let Some(r) = ticad_dsl::exec_line(&mut e, line) else { continue };
            let first = r.reply.text.lines().next().unwrap_or("").to_owned();
            let outcome = if r.reply.is_error {
                rejects += 1;
                format!("REJECT {first}")
            } else if r.reply.png.is_some() {
                "view".to_owned()
            } else {
                "ok".to_owned()
            };
            snap(&mut e, i + 1, &outcome, &r.line, &mut tsv);
            let stop = match mode.as_str() {
                "all" => false,
                "batch" => r.reply.is_error,
                _ => r.needs_attention,
            };
            if stop {
                break;
            }
        }
    }
    std::fs::write(out.join("frames.tsv"), tsv).unwrap();
    let b = e.board().unwrap();
    println!("calls {} frames {frame} rejects {rejects} unrouted {} tracks {}", calls.len(), ticad_engine::unrouted_count(b), b.tracks.len());
}
