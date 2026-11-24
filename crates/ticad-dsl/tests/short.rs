//! tl short forms run through the registry: each short form gives the same reply and the same
//! board as its long name, and no tl source names an engine method except `ref`/`refs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ticad_dsl::exec_line;
use ticad_engine::Engine;

fn engine() -> Engine {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    e
}

static SAVED: AtomicUsize = AtomicUsize::new(0);

/// A reply with its timings ("in 47ms") removed: they differ between two runs of one check.
fn untimed(s: &str) -> String {
    s.split("ms").map(|p| p.trim_end_matches(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join("ms")
}

/// Runs `short` on one engine and `long` on another, then compares the replies and the saved
/// boards byte for byte.
fn same_board(short: &str, long: &str) {
    let (mut a, mut b) = (engine(), engine());
    let ra = exec_line(&mut a, short).expect("short form line");
    let rb = exec_line(&mut b, long).expect("long name line");
    assert_eq!(untimed(&ra.reply.text), untimed(&rb.reply.text), "reply of `{short}` differs from `{long}`");
    assert_eq!(ra.reply.is_error, rb.reply.is_error, "error flag of `{short}`");
    assert_eq!(ra.reply.png, rb.reply.png, "image of `{short}`");
    let n = SAVED.fetch_add(1, Ordering::Relaxed);
    let pa: PathBuf = std::env::temp_dir().join(format!("ticad_short_{}_{n}_a.kicad_pcb", std::process::id()));
    let pb: PathBuf = std::env::temp_dir().join(format!("ticad_short_{}_{n}_b.kicad_pcb", std::process::id()));
    exec_line(&mut a, &format!("save {}", pa.display())).expect("save");
    exec_line(&mut b, &format!("save {}", pb.display())).expect("save");
    // Items made by the same command get fresh random UUIDs on each run; the lines carrying them
    // are compared as absent.
    let text = |p: &PathBuf| -> String {
        std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.contains("(uuid ")).collect::<Vec<_>>().join("\n")
    };
    let (fa, fb) = (text(&pa), text(&pb));
    assert!(fa == fb, "board after `{short}` differs from `{long}`: {} and {}", pa.display(), pb.display());
    let _ = std::fs::remove_file(&pa);
    let _ = std::fs::remove_file(&pb);
}

#[test]
fn short_forms_and_long_names_give_same_board() {
    let pairs = [
        ("?i", "board.info"),
        ("?n Net-(C10-Pad1)", "query.net Net-(C10-Pad1)"),
        ("?u 5", "query.unrouted limit=5"),
        ("?f C1", "query.footprints filter=C1 limit=200"),
        ("?fp C10", "query.footprint C10"),
        ("?s 5", "query.placement_score limit=5"),
        ("?L F.Cu", "query.layers F.Cu"),
        ("?z", "zone.list"),
        ("?p 50,50 F.Cu", "query.probe x=50mm y=50mm layer=F.Cu"),
        ("drc", "check.drc limit=20"),
        ("?v 50,50 40x30 cu", "view.render x=50mm y=50mm width=40mm height=30mm layers=cu"),
        ("mv C10 50,50 r90", "place.move C10 x=50mm y=50mm rotation=90"),
        ("rot C10 45", "place.move C10 rotation=45"),
        ("del 50,50", "edit.delete_at x=50mm y=50mm"),
        ("rip Net-(C10-Pad1)", "edit.rip_net Net-(C10-Pad1)"),
        ("outline 0,0 60,45 r2", "board.outline rect=0,0,60,45 radius=2"),
        ("outline poly 0,0 10,0 10,10", "board.outline points=\"0,0 10,0 10,10\""),
        ("@C10.1 B.Cu", "route.begin from=C10.1 layer=B.Cu"),
        ("ck s1", "checkpoint.save s1"),
    ];
    for (short, long) in pairs {
        same_board(short, long);
    }
}

#[test]
fn tl_has_no_direct_engine_calls() {
    // Engine methods a tl source may still name: the two silk methods of `ref` and `refs`, for
    // which no registry command exists yet (see `silk` in lib.rs).
    const ALLOWED: [&str; 2] = ["set_ref", "refs_auto"];
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut found = Vec::new();
    for file in ["lib.rs", "short.rs"] {
        let src = std::fs::read_to_string(format!("{dir}/{file}")).unwrap();
        for (ln, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let mut rest = code;
            while let Some(i) = rest.find("e.") {
                let before = rest[..i].chars().last();
                let name: String = rest[i + 2..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                let after = rest[i + 2 + name.len()..].chars().next();
                let is_word_start = !matches!(before, Some(c) if c.is_alphanumeric() || c == '_' || c == '.');
                if is_word_start && !name.is_empty() && after == Some('(') && !ALLOWED.contains(&name.as_str()) {
                    found.push(format!("{file}:{}: e.{name}(", ln + 1));
                }
                rest = &rest[i + 2..];
            }
        }
    }
    assert!(found.is_empty(), "tl names engine methods directly:\n{}", found.join("\n"));
}
