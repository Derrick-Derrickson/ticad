use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Board, PadKind};
use ticad_model::NetId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_net_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn setup(tag: &str) -> (TempDir, PathBuf, Arc<ticad_edit::Registry>, Engine) {
    let (dir, board) = copy_corpus_board(tag);
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, board, reg, engine)
}

fn call(engine: &mut Engine, id: &str, params: Params) -> Reply {
    engine.invoke(id, params)
}

fn select_uuids(engine: &mut Engine, uuids: &[&str]) {
    let joined = uuids.join(" ");
    let r = call(
        engine,
        "select.set",
        Params::new().with("items", Value::Text(joined)),
    );
    assert!(!r.is_error, "{}", r.text);
}

fn expected_net_items(board: &Board, net: NetId) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for t in board.tracks.iter() {
        if t.net == net {
            out.insert(t.uuid.clone());
        }
    }
    for v in board.vias.iter() {
        if v.net == net {
            out.insert(v.uuid.clone());
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if p.net == net {
                out.insert(p.uuid.clone());
            }
        }
    }
    for z in board.zones.iter() {
        if z.net == net {
            out.insert(z.uuid.clone());
        }
    }
    out
}

fn expected_net_copper(board: &Board, net: NetId) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for t in board.tracks.iter() {
        if t.net == net && t.layer.is_copper() {
            out.insert(t.uuid.clone());
        }
    }
    for v in board.vias.iter() {
        if v.net == net {
            out.insert(v.uuid.clone());
        }
    }
    for fp in board.footprints.iter() {
        for p in &fp.pads {
            if p.net == net
                && p.kind != PadKind::NpThruHole
                && !p.kind.is_aperture_only()
                && p.layers.iter().any(|l| l.is_copper())
            {
                out.insert(p.uuid.clone());
            }
        }
    }
    for z in board.zones.iter() {
        if z.net == net && z.layers.iter().any(|l| l.is_copper()) {
            out.insert(z.uuid.clone());
        }
    }
    out
}

fn find_two_rich_nets(board: &Board) -> ((NetId, String, String), (NetId, String, String)) {
    let mut found = Vec::new();
    for (idx, name) in board.nets.iter().enumerate() {
        let net = NetId(idx as u32);
        if net.is_none() || name.is_empty() {
            continue;
        }
        let track_uuid = board
            .tracks
            .iter()
            .find(|t| t.net == net)
            .map(|t| t.uuid.clone());
        let pad_uuid = board
            .footprints
            .iter()
            .flat_map(|fp| fp.pads.iter())
            .find(|p| p.net == net)
            .map(|p| p.uuid.clone());
        if let (Some(tr), Some(_pad)) = (track_uuid, pad_uuid) {
            let items = expected_net_items(board, net);
            if items.len() >= 3 {
                found.push((net, name.clone(), tr));
                if found.len() == 2 {
                    break;
                }
            }
        }
    }
    assert_eq!(
        found.len(),
        2,
        "pic_programmer should have at least two nets with tracks and pads"
    );
    (found.remove(0), found.remove(0))
}

// req: REQ_UI_117
#[test]
fn req_ui_117_select_items_of_nets() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_117");
    let sel = reg.selection();
    let board = engine.board().unwrap();
    let ((net_a, name_a, seed_a), (net_b, _name_b, seed_b)) = find_two_rich_nets(board);
    let expected_a = expected_net_items(board, net_a);
    let expected_b = expected_net_items(board, net_b);
    let mut expected_ab = expected_a.clone();
    expected_ab.extend(expected_b.iter().cloned());

    let track_uuids_a: BTreeSet<String> = board
        .tracks
        .iter()
        .filter(|t| t.net == net_a)
        .map(|t| t.uuid.clone())
        .collect();
    let expected_no_tracks: BTreeSet<String> =
        expected_a.difference(&track_uuids_a).cloned().collect();
    assert!(!track_uuids_a.is_empty());
    assert!(!expected_no_tracks.is_empty());

    // 1. Named net selects every item of that net.
    let r = call(&mut engine, "select.net", Params::new().text("net", &name_a));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items().into_iter().collect::<BTreeSet<_>>(), expected_a);

    // 2. No net name uses the nets of the current selection (here two nets).
    select_uuids(&mut engine, &[&seed_a, &seed_b]);
    let r2 = call(&mut engine, "select.net", Params::new());
    assert!(!r2.is_error, "{}", r2.text);
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        expected_ab
    );

    // 3. Respects the selection filter (disable tracks).
    let rf = call(
        &mut engine,
        "select.filter_type",
        Params::new().text("type", "tracks").with("enabled", Value::Bool(false)),
    );
    assert!(!rf.is_error, "{}", rf.text);
    let r3 = call(&mut engine, "select.net", Params::new().text("net", &name_a));
    assert!(!r3.is_error, "{}", r3.text);
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        expected_no_tracks
    );
    assert!(!call(&mut engine, "select.filter_reset", Params::new()).is_error);

    // 4. Unknown net reports an error (for the status bar).
    let r_err = call(
        &mut engine,
        "select.net",
        Params::new().text("net", "NO_SUCH_NET_123"),
    );
    assert!(r_err.is_error);
    assert!(
        r_err.text.contains("NO_SUCH_NET_123"),
        "expected unknown net name in error: {}",
        r_err.text
    );

    // 5. Empty selection with no net name returns an error.
    sel.clear();
    let r_empty = call(&mut engine, "select.net", Params::new());
    assert!(r_empty.is_error);
}

// req: REQ_UI_118
#[test]
fn req_ui_118_deselect_items_of_nets() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_118");
    let sel = reg.selection();
    let board = engine.board().unwrap();
    let ((net_a, name_a, _seed_a), (net_b, _name_b, _seed_b)) = find_two_rich_nets(board);
    let items_a = expected_net_items(board, net_a);
    let items_b = expected_net_items(board, net_b);
    let fp_uuid = board.footprints[0].uuid.clone();
    let track_uuids_a: BTreeSet<String> = board
        .tracks
        .iter()
        .filter(|t| t.net == net_a)
        .map(|t| t.uuid.clone())
        .collect();

    // Seed selection with items of net A, items of net B, and a footprint (no net).
    let mut initial: Vec<String> = items_a.iter().cloned().collect();
    initial.extend(items_b.iter().cloned());
    initial.push(fp_uuid.clone());
    sel.replace(initial);

    // 1. Named net deselects every item of net A, leaving net B and the footprint selected.
    let r = call(
        &mut engine,
        "select.net_remove",
        Params::new().text("net", &name_a),
    );
    assert!(!r.is_error, "{}", r.text);
    let mut expected_after_a = items_b.clone();
    expected_after_a.insert(fp_uuid.clone());
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        expected_after_a
    );

    // 2. Omitted net name deselects every item of the nets in the current selection (net B),
    // leaving the netless footprint selected.
    let r2 = call(&mut engine, "select.net_remove", Params::new());
    assert!(!r2.is_error, "{}", r2.text);
    assert_eq!(sel.items(), vec![fp_uuid.clone()]);

    // 3. Respects the selection filter (disable tracks -> tracks stay selected).
    sel.replace(items_a.iter().cloned().collect::<Vec<_>>());
    let rf = call(
        &mut engine,
        "select.filter_type",
        Params::new().text("type", "tracks").with("enabled", Value::Bool(false)),
    );
    assert!(!rf.is_error, "{}", rf.text);
    let r3 = call(
        &mut engine,
        "select.net_remove",
        Params::new().text("net", &name_a),
    );
    assert!(!r3.is_error, "{}", r3.text);
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        track_uuids_a
    );
    assert!(!call(&mut engine, "select.filter_reset", Params::new()).is_error);

    // 4. Unknown net reports an error (for the status bar).
    let r_err = call(
        &mut engine,
        "select.net_remove",
        Params::new().text("net", "NO_SUCH_NET_123"),
    );
    assert!(r_err.is_error);
    assert!(
        r_err.text.contains("NO_SUCH_NET_123"),
        "expected unknown net name in error: {}",
        r_err.text
    );
}

// req: REQ_RTE_092
#[test]
fn req_rte_092_select_all_copper_on_net() {
    let (_dir, _board, reg, mut engine) = setup("req_rte_092");
    let sel = reg.selection();
    let board = engine.board().unwrap();
    let ((net_a, name_a, _seed_a), _) = find_two_rich_nets(board);
    let expected_copper = expected_net_copper(board, net_a);
    assert!(!expected_copper.is_empty());
    let pad_uuids_a: BTreeSet<String> = board
        .footprints
        .iter()
        .flat_map(|fp| fp.pads.iter())
        .filter(|p| p.net == net_a)
        .map(|p| p.uuid.clone())
        .collect();
    let expected_no_pads: BTreeSet<String> =
        expected_copper.difference(&pad_uuids_a).cloned().collect();
    assert!(!pad_uuids_a.is_empty());

    // 1. Selects all copper on the chosen net.
    let r = call(
        &mut engine,
        "select.net_copper",
        Params::new().text("net", &name_a),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        expected_copper
    );

    // 2. Respects the selection filter (disable pads).
    let rf = call(
        &mut engine,
        "select.filter_type",
        Params::new().text("type", "pads").with("enabled", Value::Bool(false)),
    );
    assert!(!rf.is_error, "{}", rf.text);
    let r2 = call(
        &mut engine,
        "select.net_copper",
        Params::new().text("net", &name_a),
    );
    assert!(!r2.is_error, "{}", r2.text);
    assert_eq!(
        sel.items().into_iter().collect::<BTreeSet<_>>(),
        expected_no_pads
    );
    assert!(!call(&mut engine, "select.filter_reset", Params::new()).is_error);

    // 3. Unknown net reports an error (for the status bar).
    let r_err = call(
        &mut engine,
        "select.net_copper",
        Params::new().text("net", "NO_SUCH_NET_123"),
    );
    assert!(r_err.is_error);
    assert!(
        r_err.text.contains("NO_SUCH_NET_123"),
        "expected unknown net name in error: {}",
        r_err.text
    );
}
