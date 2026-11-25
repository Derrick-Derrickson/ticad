//! Undo sweep (T1.148): every registry command that changes the board or the design settings is run
//! through its example on the all-kinds fixture and on a corpus board. Each change is undone once
//! (the saved board and the rules state must be those of before the command) and redone (they must
//! be those of after it). A fixed-seed random sequence of commands is then undone to the start and
//! redone to the end. Every board is opened from a copy in a temp dir that a guard removes; corpus
//! boards are never written.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_edit::Registry;
use ticad_engine::Engine;
use ticad_testkit::{corpus, rules_state};

/// The corpus board the sweep runs on.
const CORPUS_BOARD: &str = "pic_programmer";

/// Length of the random sequence.
const SEQUENCE_LEN: usize = 200;

/// The seed of the random sequence.
const SEED: u64 = 0x7469_6361_6474_3134;

/// Draws allowed without a change before a sequence gives up on finding a command to run.
const DRAW_LIMIT: usize = 200;

/// Commands the sweep does not run, each with its reason. A dotted entry covers every ID under it.
const NOT_SWEPT: &[(&str, &str)] = &[
    ("board.open", "opens a board: it is not an edit of one"),
    ("board.new", "replaces the open board with a new file"),
    ("board.save", "writes a file outside the board"),
    ("board.save_template", "writes a template directory"),
    ("fab.", "writes fabrication output files"),
    ("rules.export", "writes a rule file"),
    ("script.", "runs a script file"),
    ("plugin.", "loads code from plugin files"),
    ("rules.reload", "re-reads the project files from disk: it adopts an outside edit, not a ticad change"),
    ("edit.undo", "history command: it moves through the history"),
    ("edit.redo", "history command: it moves through the history"),
    ("checkpoint.", "history command: it names a point in the history"),
    ("history.", "history command: it lists or jumps through the history"),
];

/// The examples a random sequence draws from: the swept ones that the sweep can run.
fn sequence_pool(examples: &[(String, String)]) -> Vec<(String, String)> {
    examples.iter().filter(|(id, _)| !NOT_EXERCISED.iter().any(|(x, _)| x == id)).cloned().collect()
}

/// Commands the sweep cannot run: their example is refused on both boards, because it names an
/// object, net, layer, file or active route that neither board has, or because its text is not
/// accepted by the command. Each entry gives the reason. The sweep checks that the list is exactly
/// the swept commands refused on both boards, so a command that becomes runnable leaves it, and a
/// fixed example is then exercised by the sweep.
const NOT_EXERCISED: &[(&str, &str)] = &[
    ("check.repair", "its finding does not exist: check.integrity lists none on either board"),
    ("diffpair.define", "names the nets /USB_P and /USB_N, which neither board has"),
    ("dimension.centre_mark", "its example names the placeholder <uuid>.centre"),
    ("edit.delete_at", "no track or via lies at the example's point on either board"),
    ("group.add", "needs a group made first from objects the example names"),
    ("group.create", "its example names object UUIDs that neither board has"),
    ("group.dissolve", "needs a group made first"),
    ("group.enter", "needs a group made first"),
    ("group.leave", "needs the group entered first"),
    ("group.move", "needs a group made first"),
    ("group.remove", "needs a group made first"),
    ("netgroup.define", "names the nets /DQ0 to /DQ2, which neither board has"),
    ("netlist.import", "reads board.net from the working directory, which does not exist"),
    ("object.remove", "its example names a UUID that neither board has"),
    ("object.set", "its example names U3.7, and neither board has that pad"),
    ("pinpair.define", "names the net CLK, which neither board has"),
    ("place.table", "reads positions.csv from the working directory, which does not exist"),
    ("region.bend_line", "names the region flex_tail, which neither board has"),
    ("route.auto", "needs an active route, or the pad R12.1 which neither board has"),
    ("route.commit", "needs a route with segments, or an active route"),
    ("route.pick", "needs a route with variants"),
    ("route.variants", "names pads that neither board has, or a route neither board can make"),
    ("route.via", "needs an active route, and its example is refused by the clearance check on the corpus board"),
    ("rule.add", "its example uses the condition A.NetClass=='fine', which the parser refuses"),
    ("rule.enable", "needs the rule fine_pitch, which rule.add's example cannot create"),
    ("rule.remove", "needs the rule fine_pitch, which rule.add's example cannot create"),
    ("rules.import", "reads /tmp/zse.kicad_dru, which does not exist"),
    ("rules.load_profile", "reads profiles/generic-class2.toml, which does not exist here"),
    ("ruleset.assign", "needs the rule set fine, which ruleset.define's example cannot create"),
    ("ruleset.define", "its example uses clearance=, which ruleset.define does not accept"),
    ("stack.add_span", "names the layers In1.Cu and In2.Cu, which neither board has"),
    ("stack.move_layer", "names the layer In1.Cu, which neither board has"),
    ("stack.remove_layer", "names the layer In2.Cu, which neither board has"),
    ("stack.set_material", "reads examples/materials/generic.toml, which does not exist here"),
    ("variant.remove", "needs the variant Production, which the sweep does not create"),
    ("variant.select", "needs the variant Production, which the sweep does not create"),
    ("variant.set", "needs an active variant, or the component R3, which neither board has"),
];

/// A directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_t148_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Opens `board` with the registry as its dispatch.
fn open(board: &Path, reg: &Arc<Registry>) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    e.set_dispatch(reg.clone());
    e
}

/// The all-kinds fixture, copied into `dir`. The file lives with the ticad-core tests, which hold
/// the fixture's generator.
fn open_fixture(dir: &Scratch, reg: &Arc<Registry>) -> Engine {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ticad-core/tests/fixtures/all_kinds.kicad_pcb");
    let board = dir.0.join("all_kinds.kicad_pcb");
    std::fs::copy(&src, &board).expect("copy the all-kinds fixture");
    open(&board, reg)
}

/// The corpus board, copied with the files beside it into `dir`.
fn open_corpus(dir: &Scratch, reg: &Arc<Registry>) -> Engine {
    let src = corpus(CORPUS_BOARD);
    for entry in std::fs::read_dir(src.parent().expect("board directory")).expect("read corpus board") {
        let p = entry.expect("corpus entry").path();
        if p.is_file() {
            std::fs::copy(&p, dir.0.join(p.file_name().expect("file name"))).expect("copy corpus file");
        }
    }
    open(&dir.0.join(src.file_name().expect("board file name")), reg)
}

/// The board as the text a save writes. A save refuses a board it cannot yet write, so the sweep
/// compares the text itself: equal text means equal saved bytes.
fn saved_board(e: &Engine) -> String {
    e.s().expect("a board is open").to_kicad_string()
}

fn history_len(e: &Engine) -> i64 {
    e.s().map(|s| s.history().len() as i64).unwrap_or(0)
}

/// Whether the sweep runs `id`.
fn is_swept(id: &str) -> bool {
    !NOT_SWEPT.iter().any(|(p, _)| if p.ends_with('.') { id.starts_with(p) } else { id == *p })
}

/// The (ID, example) pairs of the commands the sweep runs: those that can change the board or the
/// design settings (not read-only) and are not excluded.
fn swept_examples(reg: &Registry) -> Vec<(String, String)> {
    reg.iter()
        .filter(|s| !s.read_only && is_swept(&s.id))
        .map(|s| (s.id.clone(), s.example.clone().expect("lint requires an example")))
        .collect()
}

/// What one example did on a board.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    /// It made one history entry, which was undone and redone.
    Changed,
    /// It ran and left the board and the rules as they were.
    Unchanged,
    /// It was refused, and left the board as it was.
    Refused,
}

/// Runs each example on `e` and checks its undo and redo. Returns what each example did. The
/// engine is left in the state it had (every change is undone).
fn sweep(e: &mut Engine, label: &str, examples: &[(String, String)]) -> Vec<(String, Outcome)> {
    let mut outcomes = Vec::new();
    for (id, line) in examples {
        let before = saved_board(e);
        let before_rules = rules_state(e);
        let steps = history_len(e);
        let reply = ticad_dsl::exec_line(e, line).unwrap_or_else(|| panic!("{id} on {label}: no command in '{line}'")).reply;
        let grew = history_len(e) - steps;
        if reply.is_error {
            assert_eq!(history_len(e), steps, "{id} on {label}: refused but the history changed");
            assert!(saved_board(e) == before, "{id} on {label}: refused but the saved board changed");
            outcomes.push((id.clone(), Outcome::Refused));
            continue;
        }
        if grew == 0 {
            assert!(saved_board(e) == before && rules_state(e) == before_rules, "{id} on {label}: changed the board or rules without a history entry");
            outcomes.push((id.clone(), Outcome::Unchanged));
            continue;
        }
        assert_eq!(grew, 1, "{id} on {label}: one command made {grew} history entries");
        let edited = saved_board(e);
        let edited_rules = rules_state(e);
        assert_eq!(e.undo().unwrap_or_else(|err| panic!("{id} on {label}: undo: {}", err.0)), "undone", "{id} on {label}: undo");
        assert!(saved_board(e) == before, "{id} on {label}: undo did not restore the saved board");
        assert!(rules_state(e) == before_rules, "{id} on {label}: undo did not restore the rules state");
        assert_eq!(e.redo().unwrap_or_else(|err| panic!("{id} on {label}: redo: {}", err.0)), "redone", "{id} on {label}: redo");
        assert!(saved_board(e) == edited, "{id} on {label}: redo did not restore the edited board");
        assert!(rules_state(e) == edited_rules, "{id} on {label}: redo did not restore the edited rules state");
        assert_eq!(e.undo().unwrap_or_else(|err| panic!("{id} on {label}: undo: {}", err.0)), "undone", "{id} on {label}: second undo");
        assert!(saved_board(e) == before, "{id} on {label}: second undo did not restore the saved board");
        assert_eq!(history_len(e), steps, "{id} on {label}: history not back to its length");
        outcomes.push((id.clone(), Outcome::Changed));
    }
    outcomes
}

/// A 64-bit xorshift generator: the sequence depends only on its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The fingerprint of the state an engine is in: the saved board and the rules state.
fn fingerprint(e: &Engine) -> u64 {
    let mut h = DefaultHasher::new();
    saved_board(e).hash(&mut h);
    rules_state(e).hash(&mut h);
    h.finish()
}

/// Runs `SEQUENCE_LEN` commands drawn from `examples` with `seed`. Each step is a command that
/// makes exactly one history entry; draws that are refused or change nothing are skipped. The
/// sequence is then undone to the start and redone to the end, and every state along the way must
/// match the one it had. Returns the number of steps and the number of draws skipped.
fn run_sequence(e: &mut Engine, examples: &[(String, String)], seed: u64) -> (usize, usize) {
    let mut rng = Rng(seed);
    let start_board = saved_board(e);
    let start = fingerprint(e);
    assert_eq!(history_len(e), 0, "a fresh engine has an empty history");
    let mut states = vec![start];
    let mut ids = Vec::new();
    let mut skipped = 0;
    while ids.len() < SEQUENCE_LEN {
        let mut draws = 0;
        let id = loop {
            let (id, line) = &examples[rng.below(examples.len())];
            let before = fingerprint(e);
            let steps = history_len(e);
            let reply = ticad_dsl::exec_line(e, line).unwrap_or_else(|| panic!("{id}: no command in '{line}'")).reply;
            if !reply.is_error && history_len(e) == steps + 1 {
                break id.clone();
            }
            assert!(reply.is_error || history_len(e) == steps, "{id}: no history entry but the history changed");
            assert!(fingerprint(e) == before, "{id}: changed the board without a history entry");
            skipped += 1;
            draws += 1;
            assert!(draws < DRAW_LIMIT, "no command in the pool made a step after {DRAW_LIMIT} draws");
        };
        assert_eq!(history_len(e), ids.len() as i64 + 1, "{id}: a command rises the history by one entry");
        ids.push(id);
        states.push(fingerprint(e));
    }
    let n = ids.len();
    for i in (1..=n).rev() {
        assert_eq!(e.undo().unwrap_or_else(|err| panic!("undo of step {i} ({}): {}", ids[i - 1], err.0)), "undone", "undo of step {i} ({})", ids[i - 1]);
        assert_eq!(history_len(e), i as i64 - 1, "undo of step {i} leaves the history one shorter");
        assert!(fingerprint(e) == states[i - 1], "undo of step {i} ({}) does not restore the state before it", ids[i - 1]);
    }
    assert!(saved_board(e) == start_board, "undo to the start does not restore the saved board");
    for i in 1..=n {
        assert_eq!(e.redo().unwrap_or_else(|err| panic!("redo of step {i} ({}): {}", ids[i - 1], err.0)), "redone", "redo of step {i} ({})", ids[i - 1]);
        assert_eq!(history_len(e), i as i64, "redo of step {i} leaves the history one longer");
        assert!(fingerprint(e) == states[i], "redo of step {i} ({}) does not restore the state after it", ids[i - 1]);
    }
    (n, skipped)
}

/// Every swept command must have run on at least one board. A command refused on both boards
/// must be listed in NOT_EXERCISED, and a listed command must be refused on both.
fn check_coverage(fixture: &[(String, Outcome)], corpus: &[(String, Outcome)]) {
    let outcome = |list: &[(String, Outcome)], id: &str| list.iter().find(|(x, _)| x == id).map(|(_, o)| *o);
    let mut problems = Vec::new();
    for (id, _) in fixture {
        let both_refused = [fixture, corpus].iter().all(|l| outcome(l, id) == Some(Outcome::Refused));
        let listed = NOT_EXERCISED.iter().any(|(x, _)| x == id);
        if both_refused != listed {
            problems.push(format!("{id}: refused on both boards = {both_refused}, but NOT_EXERCISED lists it = {listed}"));
        }
    }
    for (id, _) in NOT_EXERCISED {
        if !fixture.iter().any(|(x, _)| x == id) {
            problems.push(format!("{id} in NOT_EXERCISED is not a swept command"));
        }
    }
    assert!(problems.is_empty(), "coverage:\n{}", problems.join("\n"));
}

// req: REQ_UI_174
#[test]
fn req_ui_174_every_design_change_undoes_and_redoes() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let examples = swept_examples(&reg);
    assert!(!examples.is_empty(), "no swept commands");

    let fixture_dir = Scratch::new("sweep_fixture");
    let mut fixture = open_fixture(&fixture_dir, &reg);
    let on_fixture = sweep(&mut fixture, "the fixture", &examples);

    let corpus_dir = Scratch::new("sweep_corpus");
    let mut board = open_corpus(&corpus_dir, &reg);
    let on_corpus = sweep(&mut board, CORPUS_BOARD, &examples);

    check_coverage(&on_fixture, &on_corpus);
    let changed = |l: &[(String, Outcome)]| l.iter().filter(|(_, o)| *o == Outcome::Changed).count();
    assert!(changed(&on_fixture) > 0 && changed(&on_corpus) > 0, "the sweep changed nothing");
}

// req: REQ_UI_174
#[test]
fn req_ui_174_random_sequence_undoes_and_redoes() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let examples = sequence_pool(&swept_examples(&reg));
    let dir = Scratch::new("sequence_174");
    let mut e = open_corpus(&dir, &reg);
    let (steps, _) = run_sequence(&mut e, &examples, SEED);
    assert_eq!(steps, SEQUENCE_LEN);
}

// req: REQ_UI_176
#[test]
fn req_ui_176_every_command_is_exactly_one_step() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let examples = sequence_pool(&swept_examples(&reg));
    let dir = Scratch::new("sequence_176");
    let mut e = open_corpus(&dir, &reg);
    let (steps, _) = run_sequence(&mut e, &examples, SEED ^ 0x176);
    assert_eq!(steps, SEQUENCE_LEN);
}
