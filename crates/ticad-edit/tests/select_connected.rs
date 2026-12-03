use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Board, TrackGeom};
use ticad_model::units::Point;
use ticad_model::NetId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_connected_{}_{}_{}",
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

fn track_endpoints(geom: &TrackGeom) -> (Point, Point) {
    match geom {
        TrackGeom::Segment { a, b } => (*a, *b),
        TrackGeom::Arc { start, end, .. } => (*start, *end),
    }
}

fn item_ref_uuid(board: &Board, item: ItemRef) -> Option<String> {
    match item {
        ItemRef::Track(i) => board.tracks.nth(i as usize).map(|t| t.uuid.clone()),
        ItemRef::Via(i) => board.vias.nth(i as usize).map(|v| v.uuid.clone()),
        ItemRef::Pad { fp, pad } => board
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .map(|p| p.uuid.clone()),
        ItemRef::ZoneFill { zone, .. } => board.zones.nth(zone as usize).map(|z| z.uuid.clone()),
        _ => None,
    }
}

fn expected_track_set(board: &Board, start_track_idx: usize) -> BTreeSet<String> {
    let start = &board.tracks[start_track_idx];
    let net = start.net;
    let layer = start.layer;

    // Build endpoint -> track indices map for same-net, same-layer tracks.
    let mut by_pt: HashMap<Point, Vec<usize>> = HashMap::new();
    for (idx, tr) in board.tracks.iter().enumerate() {
        if tr.net == net && tr.layer == layer {
            let (a, b) = track_endpoints(&tr.geom);
            by_pt.entry(a).or_default().push(idx);
            if b != a {
                by_pt.entry(b).or_default().push(idx);
            }
        }
    }

    // Collect pad and via positions on this net/layer to detect terminal stops.
    let mut stops: HashSet<Point> = HashSet::new();
    for v in board.vias.iter() {
        if v.net == net {
            stops.insert(v.pos);
        }
    }
    for fp in board.footprints.iter() {
        for pad in &fp.pads {
            if pad.net == net && pad.layers.contains(layer) {
                stops.insert(pad.pos);
            }
        }
    }

    let mut visited = HashSet::from([start_track_idx]);
    let mut q = VecDeque::from([start_track_idx]);
    while let Some(cur) = q.pop_front() {
        let (a, b) = track_endpoints(&board.tracks[cur].geom);
        for pt in [a, b] {
            if stops.contains(&pt) {
                continue;
            }
            if let Some(neigh) = by_pt.get(&pt)
                && neigh.len() == 2
            {
                for &n in neigh {
                    if n != cur && visited.insert(n) {
                        q.push_back(n);
                    }
                }
            }
        }
    }
    visited
        .into_iter()
        .map(|i| board.tracks[i].uuid.clone())
        .collect()
}

fn expected_net_copper(board: &Board, net: NetId) -> BTreeSet<String> {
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

fn find_widening_seed(engine: &Engine) -> (usize, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let board = engine.board().unwrap();
    let idx = engine.item_index().unwrap();
    let copper: &CopperIndex = idx.copper();
    let conn = engine.connectivity().unwrap();

    for (t_idx, tr) in board.tracks.iter().enumerate() {
        if tr.net.is_none() {
            continue;
        }
        let seg_set = BTreeSet::from([tr.uuid.clone()]);
        let trk_set = expected_track_set(board, t_idx);
        if trk_set.len() < 2 {
            continue;
        }
        let Some(cu_idx) = copper
            .items
            .iter()
            .position(|ci| ci.item == ItemRef::Track(t_idx as u32))
        else {
            continue;
        };
        let cluster = conn.cluster[cu_idx];
        let mut conn_set = BTreeSet::new();
        for (j, ci) in copper.items.iter().enumerate() {
            if conn.cluster[j] == cluster
                && matches!(ci.item, ItemRef::Track(_) | ItemRef::Via(_))
                && let Some(u) = item_ref_uuid(board, ci.item)
            {
                conn_set.insert(u);
            }
        }
        let net_set = expected_net_copper(board, tr.net);
        if seg_set.len() < trk_set.len()
            && trk_set.len() < conn_set.len()
            && conn_set.len() < net_set.len()
        {
            return (t_idx, seg_set, trk_set, conn_set, net_set);
        }
    }
    panic!("pic_programmer should have a track segment with 4 distinct widening sets");
}

// req: REQ_UI_116
#[test]
fn req_ui_116_select_connected_widens_segment_track_connection_net() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_116");
    let sel = reg.selection();
    let (t_idx, seg_set, trk_set, conn_set, net_set) = find_widening_seed(&engine);
    let seed_uuid = engine.board().unwrap().tracks[t_idx].uuid.clone();

    select_uuids(&mut engine, &[&seed_uuid]);

    // 1st invocation: segment
    let r1 = call(&mut engine, "select.connected", Params::new());
    assert!(!r1.is_error, "{}", r1.text);
    let got1: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got1, seg_set, "1st invocation should select the segment");

    // 2nd invocation: track (to the next junction or pad)
    let r2 = call(&mut engine, "select.connected", Params::new());
    assert!(!r2.is_error, "{}", r2.text);
    let got2: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got2, trk_set, "2nd invocation should widen to the track");
    assert!(seg_set.is_subset(&got2));

    // 3rd invocation: full connection between pads
    let r3 = call(&mut engine, "select.connected", Params::new());
    assert!(!r3.is_error, "{}", r3.text);
    let got3: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got3, conn_set, "3rd invocation should widen to the connection");
    assert!(trk_set.is_subset(&got3));

    // 4th invocation: whole net
    let r4 = call(&mut engine, "select.connected", Params::new());
    assert!(!r4.is_error, "{}", r4.text);
    let got4: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got4, net_set, "4th invocation should widen to the whole net");
    assert!(conn_set.is_subset(&got4));

    // 5th invocation: stays at whole net
    let r5 = call(&mut engine, "select.connected", Params::new());
    assert!(!r5.is_error, "{}", r5.text);
    let got5: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got5, net_set);
}

#[test]
fn select_connected_resets_level_when_selection_changes() {
    let (_dir, _board, reg, mut engine) = setup("reset_on_change");
    let sel = reg.selection();
    let (t_idx, seg_set, trk_set, _conn_set, _net_set) = find_widening_seed(&engine);
    let seed_uuid = engine.board().unwrap().tracks[t_idx].uuid.clone();

    select_uuids(&mut engine, &[&seed_uuid]);
    assert!(!call(&mut engine, "select.connected", Params::new()).is_error);
    assert!(!call(&mut engine, "select.connected", Params::new()).is_error);
    assert_eq!(sel.items().into_iter().collect::<BTreeSet<_>>(), trk_set);

    // Mutate selection externally (replace with the same seed segment via select.set,
    // or clear and re-select): level must reset to Segment.
    sel.clear();
    select_uuids(&mut engine, &[&seed_uuid]);
    assert!(!call(&mut engine, "select.connected", Params::new()).is_error);
    assert_eq!(sel.items().into_iter().collect::<BTreeSet<_>>(), seg_set);
}

#[test]
fn select_connected_errors_when_nothing_selected() {
    let (_dir, _board, _reg, mut engine) = setup("empty");
    let r = call(&mut engine, "select.connected", Params::new());
    assert!(r.is_error);
}
