use std::path::Path;
use ticad_dsl::*;
use ticad_engine::Engine;

fn engine() -> Engine {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    e
}

#[test]
fn script_routes_a_net() {
    let mut e = engine();
    let r = exec_script(&mut e, "@RV3.2\n> @C10.1\n.\n?n Net-(C10-Pad1)\n", false);
    let s = summarize(&r);
    println!("{s}");
    assert!(s.contains("unrouted: 0"), "{s}");
}

#[test]
fn streaming_stops_on_reject() {
    let mut e = engine();
    let mut sx = StreamExec::default();
    // Chunks split mid-line, as tokens arrive.
    let chunks = ["@IC1", ".5\n> 19", "5,110.145\n> 200,200\n", "."];
    let mut all = Vec::new();
    let mut stopped = false;
    for c in chunks {
        let (r, stop) = sx.push(&mut e, c);
        all.extend(r);
        if stop {
            stopped = true;
            break;
        }
    }
    let s = summarize(&all);
    println!("{s}");
    assert!(stopped);
    assert!(s.contains("REJECT"));
    assert_eq!(all.len(), 2, "must stop before executing later lines");
}
