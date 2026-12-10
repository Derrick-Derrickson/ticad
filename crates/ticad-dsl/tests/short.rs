//! tl short forms run through the registry: each short form gives the same reply and the same
//! board as its long name, no tl source names an engine method, and the deny and manual filters
//! see every name of a command.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ticad_dsl::short::{self, SHORT_FORMS};
use ticad_dsl::{exec_line, exec_line_filtered, LineResult};
use ticad_engine::Engine;

/// An engine on a private copy of the corpus board: commands such as `netclass` write the
/// project file next to the board, which must never touch the corpus. The copy is removed on drop.
struct Eng {
    e: Engine,
    dir: PathBuf,
}

impl std::ops::Deref for Eng {
    type Target = Engine;
    fn deref(&self) -> &Engine {
        &self.e
    }
}

impl std::ops::DerefMut for Eng {
    fn deref_mut(&mut self) -> &mut Engine {
        &mut self.e
    }
}

impl Drop for Eng {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The files one test writes (fixture tl files, saved boards), in a directory removed on drop.
struct Scratch(PathBuf);

static SCRATCH: AtomicUsize = AtomicUsize::new(0);

impl Scratch {
    fn new() -> Scratch {
        let n = SCRATCH.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("ticad_short_{}_scratch{n}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

static COPIES: AtomicUsize = AtomicUsize::new(0);

/// A test that found no corpus board: fails, unless `TICAD_NO_CORPUS=1` is set, in which case the
/// skip is printed. A test never passes silently without its input.
fn skip_or_fail(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus or set TICAD_NO_CORPUS=1 to skip");
}

/// The corpus board `rel` under `corpus/boards`, searched upwards from this crate so that a
/// worktree finds the main checkout's corpus. `TICAD_CORPUS` names the boards directory instead.
/// `None` when the board is not there; `TICAD_CORPUS` naming a missing board is a misconfiguration and panics.
fn corpus_board(rel: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("TICAD_CORPUS") {
        let p = PathBuf::from(root).join(rel);
        assert!(p.exists(), "corpus board {} missing", p.display());
        return Some(p);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join("corpus/boards").join(rel)).find(|p| p.exists())
}

/// An engine on a copy of the multichannel corpus board; `None` (after `skip_or_fail`) when the
/// corpus is not there.
fn engine(test: &str) -> Option<Eng> {
    let Some(src) = corpus_board("multichannel/multichannel_mixer-unrouted.kicad_pcb") else {
        skip_or_fail(test, "corpus board multichannel_mixer-unrouted not found");
        return None;
    };
    let n = COPIES.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ticad_short_{}_board{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The guard exists before the copy, so a failed copy or open still removes the directory.
    let mut eng = Eng { e: Engine::new(), dir: dir.clone() };
    let board = dir.join("multichannel_mixer-unrouted.kicad_pcb");
    std::fs::copy(&src, &board).unwrap();
    eng.e.open(&board).unwrap();
    Some(eng)
}

/// A reply with its timings ("in 47ms", "in 5µs", "in 1.2s") removed: they differ between two runs
/// of one check. A timing is a number directly followed by `ms`, `µs` or `s` and then a non-letter.
fn untimed(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        let starts = c[i].is_ascii_digit() && (i == 0 || !(c[i - 1].is_alphanumeric() || c[i - 1] == '.' || c[i - 1] == '_'));
        if starts {
            let mut j = i;
            while j < c.len() && (c[j].is_ascii_digit() || c[j] == '.') {
                j += 1;
            }
            let unit = if matches!(c.get(j), Some('m' | 'µ' | 'n')) && c.get(j + 1) == Some(&'s') {
                2
            } else if c.get(j) == Some(&'s') {
                1
            } else {
                0
            };
            if unit > 0 && !c.get(j + unit).is_some_and(|x| x.is_alphanumeric()) {
                out.push_str("<t>");
                i = j + unit;
                continue;
            }
            out.extend(&c[i..j]);
            i = j;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

#[test]
fn untimed_strips_ms_us_ns_and_seconds_only() {
    assert_eq!(untimed("ok in 47ms; in 5µs; in 888ns; in 1.2s; in 1s."), "ok in <t>; in <t>; in <t>; in <t>; in <t>.");
    assert_eq!(untimed("3 segments, 2 vias, R1.2s, U3 10mm"), "3 segments, 2 vias, R1.2s, U3 10mm");
}

fn script<S: AsRef<str>>(lines: &[S]) -> Vec<String> {
    lines.iter().map(|l| l.as_ref().to_owned()).collect()
}

/// A tl file in the scratch directory, for the commands that read one.
fn fixture(scratch: &Scratch, name: &str, text: &str) -> String {
    let p = scratch.file(name);
    std::fs::write(&p, text).unwrap();
    p.display().to_string()
}

/// Runs `short` line by line on one engine and `long` on another, then compares each reply
/// (text, error flag, image) and the saved boards byte for byte.
fn same_script(short: &[String], long: &[String]) {
    assert_eq!(short.len(), long.len(), "scripts of different length: {short:?} and {long:?}");
    let scratch = Scratch::new();
    let (Some(mut a), Some(mut b)) = (engine("same_script"), engine("same_script")) else { return };
    for (sl, ll) in short.iter().zip(long) {
        let (ra, rb): (Option<LineResult>, Option<LineResult>) = (exec_line(&mut *a, sl), exec_line(&mut *b, ll));
        match (ra, rb) {
            (None, None) => {}
            (Some(ra), Some(rb)) => {
                // Each engine works on its own copy of the board, so paths in replies differ.
                let (ta, tb) = (ra.reply.text.replace(&a.dir.display().to_string(), "<dir>"), rb.reply.text.replace(&b.dir.display().to_string(), "<dir>"));
                assert_eq!(untimed(&ta), untimed(&tb), "reply of `{sl}` differs from `{ll}`");
                assert_eq!(ra.reply.is_error, rb.reply.is_error, "error flag of `{sl}`");
                assert_eq!(ra.reply.png, rb.reply.png, "image of `{sl}`");
            }
            _ => panic!("`{sl}` and `{ll}` do not both run"),
        }
    }
    let (pa, pb) = (scratch.file("a.kicad_pcb"), scratch.file("b.kicad_pcb"));
    exec_line(&mut *a, &format!("save {}", pa.display())).expect("save");
    exec_line(&mut *b, &format!("save {}", pb.display())).expect("save");
    // Items made by the same command get fresh random UUIDs on each run; the lines carrying them
    // are compared as absent.
    let text = |p: &PathBuf| -> String {
        std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.contains("(uuid ")).collect::<Vec<_>>().join("\n")
    };
    let (fa, fb) = (text(&pa), text(&pb));
    assert!(fa == fb, "board after `{short:?}` differs from `{long:?}`: {} and {}", pa.display(), pb.display());
}

/// Every pair: a tl script and the same work written with registry long names. Route words need
/// a sequence (begin, then to/via/commit), so each pair is a whole script.
fn cases(scratch: &Scratch) -> Vec<(Vec<String>, Vec<String>)> {
    let netlist = fixture(scratch, "netlist.net", "(export (version D)\n (components)\n (nets))\n");
    let table = fixture(scratch, "place.csv", "ref,x,y,rot\nC10,50,50,90\n");
    let save = scratch.file("save.kicad_pcb").display().to_string();
    vec![
        // Routing: begin with layer, width and net; abs and rel segments; via; undo; commit.
        (
            script(&["@C10.1 F.Cu w0.2 net Net-(C10-Pad1)", "> 60,40", "> +5,+0", "v B.Cu", "> 60,50", "u", "> 50,50", "c"]),
            script(&[
                "route.begin from=C10.1 layer=F.Cu width=0.2mm net=\"Net-(C10-Pad1)\"",
                "route.to x=60mm y=40mm",
                "route.to dx=5mm dy=0mm",
                "route.via layer=B.Cu",
                "route.to x=60mm y=50mm",
                "route.undo steps=1",
                "route.to x=50mm y=50mm",
                "route.commit",
            ]),
        ),
        (
            script(&["@C10.1 B.Cu", "> +2,-2", "> @C10.1", "."]),
            script(&["route.begin from=C10.1 layer=B.Cu", "route.to dx=2mm dy=-2mm", "route.to pad=C10.1", "route.commit"]),
        ),
        (
            script(&["@C10.1 F.Cu", "> +3,+3", "x"]),
            script(&["route.begin from=C10.1 layer=F.Cu", "route.to dx=3mm dy=3mm", "route.abort"]),
        ),
        (
            script(&["@C10.1 F.Cu", ">> @C11.1"]),
            script(&["route.begin from=C10.1 layer=F.Cu", "route.auto target=@C11.1"]),
        ),
        (
            script(&["@C10.1 F.Cu", ">! 55,45"]),
            script(&["route.begin from=C10.1 layer=F.Cu", "route.shove x=55mm y=45mm"]),
        ),
        (
            script(&["?alt @C10.1 @C11.1 2", "pick 1"]),
            script(&["route.variants from=@C10.1 to=@C11.1 count=2", "route.pick index=1"]),
        ),
        (script(&["autolayers F.Cu,B.Cu"]), script(&["route.auto_layers layers=F.Cu,B.Cu"])),
        // Copper areas and rule areas; zone settings; netclass.
        (
            script(&["zone GND F.Cu 0,0 60,45 clearance=0.2"]),
            script(&["zone.add net=GND layers=F.Cu settings=\"0,0 60,45 clearance=0.2\""]),
        ),
        (
            script(&["keepout F.Cu 10,10 20,20 tracks=no"]),
            script(&["zone.keepout layers=F.Cu settings=\"10,10 20,20 tracks=no\""]),
        ),
        (script(&["zoneset GND clearance=0.3", "?z"]), script(&["zone.set select=GND settings=\"clearance=0.3\"", "zone.list"])),
        (
            script(&["netclass Default clearance=0.15 width=0.25"]),
            script(&["netclass.set name=Default settings=\"clearance=0.15 width=0.25\""]),
        ),
        // Queries, with each view option.
        (script(&["?L F.Cu"]), script(&["query.layers F.Cu"])),
        (script(&["?v 50,50 40x30 cu"]), script(&["view.render x=50mm y=50mm width=40mm height=30mm layers=cu"])),
        (
            script(&["?v fit:ref:C10 t256 cu"]),
            script(&["view.render fit=ref:C10 tokens=256 layers=cu"]),
        ),
        (
            script(&["?v 50,50 40x30 all hl GND"]),
            script(&["view.render x=50mm y=50mm width=40mm height=30mm layers=all highlight_net=GND"]),
        ),
        (
            script(&["?v fit:net:GND heat on F.Cu"]),
            script(&["view.render fit=net:GND heat=true active=F.Cu"]),
        ),
        (
            script(&["?v fit:pad:C10.1 F.Cu,B.Cu", "?v fit:board"]),
            script(&["view.render fit=pad:C10.1 layers=F.Cu,B.Cu", "view.render fit=board"]),
        ),
        (script(&["?p 50,50 F.Cu"]), script(&["query.probe x=50mm y=50mm layer=F.Cu"])),
        (script(&["?n Net-(C10-Pad1)"]), script(&["query.net Net-(C10-Pad1)"])),
        (script(&["?u 5"]), script(&["query.unrouted limit=5"])),
        (script(&["?f C1"]), script(&["query.footprints filter=C1 limit=200"])),
        (script(&["?fp C10"]), script(&["query.footprint C10"])),
        (script(&["?i"]), script(&["board.info"])),
        (script(&["?s 5"]), script(&["query.placement_score limit=5"])),
        (script(&["drc", "drc 0,0,60,45"]), script(&["check.drc limit=20", "check.drc region=0,0,60,45 limit=20"])),
        // Edits: footprints, tracks, references, undo and redo.
        (
            script(&["mv C10 50,50 r90", "mv C10 ref:RP1", "mv C10 ref:RP1 r90"]),
            script(&[
                "place.move C10 x=50mm y=50mm rotation=90",
                "place.move C10 at=ref:RP1",
                "place.move C10 at=ref:RP1 rotation=90",
            ]),
        ),
        (script(&["rot C10 45"]), script(&["place.move C10 rotation=45"])),
        (script(&["del 50,50", "del 50,50 F.Cu", "del 50,50 all"]), script(&[
            "edit.delete_at x=50mm y=50mm",
            "edit.delete_at x=50mm y=50mm layer=F.Cu",
            "edit.delete_at x=50mm y=50mm layer=all",
        ])),
        (script(&["rip Net-(C10-Pad1)"]), script(&["edit.rip_net Net-(C10-Pad1)"])),
        (
            script(&["outline 0,0 60,45 r2", "outline poly 0,0 10,0 10,10"]),
            script(&["board.outline rect=0,0,60,45 radius=2", "board.outline points=\"0,0 10,0 10,10\""]),
        ),
        (
            script(&["ref C10 50,50 r30", "ref C10 hide", "ref C10 show"]),
            script(&["silk.ref C10 x=50mm y=50mm rotation=30", "silk.ref C10 hidden=true", "silk.ref C10 hidden=false"]),
        ),
        (script(&["refs auto", "refs auto hide"]), script(&["silk.refs_auto", "silk.refs_auto hide=true"])),
        (
            script(&["mv C10 50,50", "undo", "redo"]),
            script(&["place.move C10 x=50mm y=50mm", "edit.undo", "edit.redo"]),
        ),
        (
            script(&["ck s1", "mv C10 50,50", "diff s1", "rs s1"]),
            script(&["checkpoint.save s1", "place.move C10 x=50mm y=50mm", "checkpoint.diff s1", "checkpoint.restore s1"]),
        ),
        (script(&["fill"]), script(&["zone.fill_all"])),
        (
            script(&[&format!("netlist {netlist} lib /nonexistent")]),
            script(&[&format!("netlist.import path={netlist} libs=/nonexistent")]),
        ),
        (
            script(&[&format!("place {table}")]),
            script(&[&format!("place.table path={table}")]),
        ),
        (
            script(&[&format!("save {save}")]),
            script(&[&format!("board.save path={save}")]),
        ),
    ]
}

/// `fin` searches for routes within a time budget, so its board and report depend on the run;
/// these pairs are checked by `timed_pairs_run_the_same_command` instead.
fn timed_cases() -> Vec<(Vec<String>, Vec<String>)> {
    vec![
        (script(&["fin 0 norip on F.Cu"]), script(&["route.finish seconds=0 rip=false on=F.Cu"])),
        (script(&["fin 0"]), script(&["route.finish seconds=0 rip=true"])),
    ]
}

#[test]
fn short_forms_and_long_names_give_same_board() {
    let scratch = Scratch::new();
    for (short, long) in cases(&scratch) {
        same_script(&short, &long);
    }
}

#[test]
fn timed_pairs_run_the_same_command() {
    for (short, long) in timed_cases() {
        let (Some(mut a), Some(mut b)) = (engine("timed_pairs_run_the_same_command"), engine("timed_pairs_run_the_same_command")) else { return };
        for (sl, ll) in short.iter().zip(&long) {
            let ra = exec_line(&mut *a, sl).expect("a line");
            let rb = exec_line(&mut *b, ll).expect("a line");
            assert_eq!(ra.reply.is_error, rb.reply.is_error, "error flag of `{sl}`");
            let head = |t: &str| t.split(" in ").next().unwrap_or("").to_owned();
            assert_eq!(head(&ra.reply.text), head(&rb.reply.text), "`{sl}` and `{ll}` report differently");
            assert!(ra.reply.text.starts_with("FINISH"), "`{sl}` runs route.finish: {}", ra.reply.text);
        }
    }
}

#[test]
fn every_short_form_is_tested_and_runs_its_registry_id() {
    let mut covered = BTreeSet::new();
    let scratch = Scratch::new();
    for (short, _) in cases(&scratch).into_iter().chain(timed_cases()) {
        for line in &short {
            let mut toks = line.split_whitespace();
            let word = toks.next().unwrap();
            let sf = short::find(word).unwrap_or_else(|| panic!("`{line}` is not a short form"));
            covered.insert(sf.word);
            let rest: Vec<&str> = toks.collect();
            if let Ok(rewritten) = (sf.rewrite)(word, &rest) {
                assert_eq!(rewritten.split_whitespace().next(), Some(sf.id), "`{line}` does not run {}", sf.id);
            }
        }
    }
    let untested: Vec<&str> = SHORT_FORMS.iter().map(|s| s.word).filter(|w| !covered.contains(w)).collect();
    assert!(untested.is_empty(), "short forms without a pair in short_forms_and_long_names_give_same_board: {untested:?}");
}

#[test]
fn short_form_ids_are_registry_commands() {
    let reg = ticad_edit::commands::registry();
    for sf in SHORT_FORMS {
        assert!(reg.get(sf.id).is_some_and(|s| s.id == sf.id), "short form {} names no registry command {}", sf.word, sf.id);
    }
}

#[test]
fn deny_list_refuses_short_forms_ids_and_aliases_alike() {
    let Some(mut e) = engine("deny_list_refuses_short_forms_ids_and_aliases_alike") else { return };
    let deny = vec!["?p".to_string(), "mv".to_string()];
    for line in ["?p 50,50", "query.probe x=50mm y=50mm", "probe x=50mm y=50mm", "rot C10 45", "place.move C10 x=50mm y=50mm"] {
        let r = exec_line_filtered(&mut *e, line, false, &deny).expect("a line");
        let denied = r.reply.is_error && r.reply.text.contains("not available");
        assert!(denied, "`{line}` should be refused by deny [?p, mv], got: {}", r.reply.text);
    }
    // A name outside the deny list still runs.
    let r = exec_line_filtered(&mut *e, "?n GND", false, &deny).expect("a line");
    assert!(!r.reply.text.contains("not available"), "?n is not denied");
    // A wildcard denies every name it matches.
    let deny = vec!["query.*".to_string()];
    for line in ["?n GND", "query.net GND", "net GND"] {
        let r = exec_line_filtered(&mut *e, line, false, &deny).expect("a line");
        assert!(r.reply.is_error && r.reply.text.contains("not available"), "`{line}` should be refused by query.*");
    }
}

#[test]
fn manual_mode_refuses_auto_routing_by_id_and_word() {
    let Some(mut e) = engine("manual_mode_refuses_auto_routing_by_id_and_word") else { return };
    let refused = [
        ">>", ">!", "?alt", "pick", "fin", "route.auto C1.2", "route.shove x=50mm y=50mm", "route.variants C10.1 C11.1", "route.pick index=0",
        "route.finish",
    ];
    for line in refused {
        let r = exec_line_filtered(&mut *e, line, true, &[]).expect("a line");
        assert!(r.reply.is_error && r.reply.text.contains("auto-routing is disabled"), "`{line}` should be refused in manual mode");
    }
    // Manual routing still runs.
    let r = exec_line_filtered(&mut *e, "@C10.1 B.Cu", true, &[]).expect("a line");
    assert!(!r.reply.is_error, "manual begin runs: {}", r.reply.text);
    let r = exec_line_filtered(&mut *e, "route.commit", true, &[]).expect("a line");
    assert!(!r.reply.text.contains("auto-routing"), "route.commit is manual routing");
}

#[test]
fn tl_has_no_direct_engine_calls() {
    // Every tl module, found by walking the source directory: no `.method(` or `Engine::method(`
    // on any receiver, for any method of an `impl Engine` block in ticad-engine. Two exceptions:
    // the registry door (a registry command runs through `invoke`; the dispatcher is its
    // plumbing), and constructors, which tl never uses on an engine (`Registry::new`, `Params::new`
    // and the like share the name).
    const EXEMPT: [&str; 5] = ["invoke", "dispatcher", "set_dispatch", "new", "default"];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let methods = engine_methods(&root.join("../ticad-engine/src"));
    assert!(methods.len() > 50, "found only {} Engine methods", methods.len());
    let mut files = Vec::new();
    rs_files(&root.join("src"), &mut files);
    assert!(files.len() >= 4, "tl modules not found: {files:?}");
    let mut found = Vec::new();
    for file in &files {
        let src = std::fs::read_to_string(file).unwrap();
        for (ln, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for name in identifiers_before_call(code) {
                if methods.contains(name.as_str()) && !EXEMPT.contains(&name.as_str()) {
                    found.push(format!("{}:{}: .{name}(", file.display(), ln + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "tl names engine methods directly:\n{}", found.join("\n"));
}

/// Names `x` of every `.x(` (method or path call `Engine::x(`) in one line of code.
fn identifiers_before_call(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = code.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c == b'(' {
            let mut j = i;
            while j > 0 && (b[j - 1].is_ascii_alphanumeric() || b[j - 1] == b'_') {
                j -= 1;
            }
            if j > 0 && j < i && (b[j - 1] == b'.' || (j >= 2 && &code[j - 2..j] == "::")) {
                out.push(code[j..i].to_string());
            }
        }
    }
    out
}

/// The names of the `pub fn`s in every `impl Engine { .. }` block of the engine crate.
fn engine_methods(dir: &Path) -> BTreeSet<String> {
    let mut files = Vec::new();
    rs_files(dir, &mut files);
    let mut out = BTreeSet::new();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let mut inside = false;
        for line in src.lines() {
            if line.starts_with("impl Engine {") {
                inside = true;
            } else if inside && line == "}" {
                inside = false;
            } else if inside
                && let Some(rest) = line.strip_prefix("    pub fn ") {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    out.insert(name);
                }
        }
    }
    out
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn tl_route_coord_forms_match_submit_typed_coord() {
    use std::sync::Arc;
    use ticad_core::Snapshot;
    use ticad_edit::tool::{Input, Tool, ToolStep};
    use ticad_edit::{CoordDisplay, DisplayUnits, EditorState, UnitsHandle};
    use ticad_model::numeric::LengthUnit;
    use ticad_model::Board;

    struct DummyTool;
    impl Tool for DummyTool {
        fn id(&self) -> &str {
            "dummy"
        }
        fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
            ToolStep::cont()
        }
    }

    let scratch = Scratch::new();
    let pcb = fixture(
        &scratch,
        "empty.kicad_pcb",
        "(kicad_pcb (version 20240108) (generator \"test\") (layers (0 \"F.Cu\" signal)) (net 0 \"\") (net 1 \"SIG\"))\n",
    );
    let mut eng = Engine::new();
    eng.open(Path::new(&pcb)).expect("open minimal board");

    let coords = [
        "100mil,2mm",
        "10mm/2,2*5mm",
        "+100mil,-500um",
        "+-1,+-2",
        "5<90deg",
    ];

    let r0 = exec_line(&mut eng, "@10,10 F.Cu net SIG").expect("route begin");
    assert!(!r0.reply.is_error, "begin failed: {}", r0.reply.text);
    for c in coords {
        let line = format!("> {c}");
        let res = exec_line(&mut eng, &line).expect("route to");
        assert!(!res.reply.is_error, "`{line}` failed: {}", res.reply.text);
    }
    let commit = exec_line(&mut eng, ".").expect("commit");
    assert!(!commit.reply.is_error, "commit failed: {}", commit.reply.text);

    let tracks = &eng.board().unwrap().tracks;
    assert_eq!(tracks.len(), coords.len(), "expected one segment per `>` step");

    // Drive the GUI typed-coordinate entry path with the default display (Y-down, page origin, mm).
    let snap = Snapshot::new(0, Arc::new(Board::new()));
    let mut state = EditorState::with_default_tool(Box::new(DummyTool));
    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mm, 6));
    state.attach_units(units);
    let display = CoordDisplay::default();

    state.submit_typed_coord("10,10", &display, &snap).expect("start point");
    for (idx, c) in coords.iter().enumerate() {
        let (expected, _) = state.submit_typed_coord(c, &display, &snap).expect("gui coord");
        let head = match tracks[idx].geom {
            ticad_model::TrackGeom::Segment { b, .. } => b,
            ticad_model::TrackGeom::Arc { end, .. } => end,
        };
        assert_eq!(head, expected, "tl `> {c}` head mismatch");
    }
}
