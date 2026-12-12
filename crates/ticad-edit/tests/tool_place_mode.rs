use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::ops::Op;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::pick::pick;
use ticad_edit::tools::place_mode::{PlaceModeTool, PLACE_MODE_TOOL_ID};
use ticad_edit::{
    CommandSpec, ContextSpec, EditorState, Input, Key, Modifiers, MouseButton, Registry,
    SelectTool, Selection, SelectionState, ToolStep,
};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::item::ItemKind;
use ticad_model::units::{Nm, Point};
use ticad_model::{LayerId, NetId, Track, TrackGeom};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_tool_place_mode_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Arc<Snapshot>) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let snap = e.snapshot().unwrap();
    (dir, e, snap)
}

fn drag(state: &mut EditorState, from: Point, to: Point, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::PointerDown {
            point: from,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: to,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: to,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

fn click(state: &mut EditorState, at: Point, modifiers: Modifiers, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::PointerDown {
            point: at,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: at,
            button: MouseButton::Left,
            modifiers,
        },
        snap,
    )
}

// req: REQ_BRD_120
#[test]
fn req_brd_120_placement_mode_click_drags_component_ignores_tracks() {
    let (_dir, mut engine, snap) = open_corpus_copy("req_brd_120");
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let place_tool = PlaceModeTool::new(selection.clone(), appearance.clone());

    // Pick an unlocked footprint with at least one pad.
    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked && !f.pads.is_empty())
        .expect("expected an unlocked footprint with pads")
        .clone();
    let pad_pt = fp.pads[0].pos;

    // Add a track directly through the pad's position so pad and track overlap.
    let track = Track {
        uuid: "test-overlap-track-001".into(),
        geom: TrackGeom::Segment {
            a: Point::new(pad_pt.x - 2_000_000, pad_pt.y),
            b: Point::new(pad_pt.x + 2_000_000, pad_pt.y),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
    };
    engine.apply(vec![Op::AddTrack(track.clone())]).unwrap();
    let snap = engine.snapshot().unwrap();

    // Verify the placement filter ignores tracks and other copper while keeping pads/footprints.
    let place_filter = place_tool.selection_filter();
    assert!(!place_filter.tracks);
    assert!(!place_filter.vias);
    assert!(!place_filter.zones);
    assert!(place_filter.pads);
    assert!(place_filter.footprints);

    let picked = pick(pad_pt, 500_000, &place_filter, &appearance.get(), &snap);
    assert!(
        picked.iter().all(|c| c.kind != ItemKind::Track && c.kind != ItemKind::Via && c.kind != ItemKind::Zone),
        "placement mode picking must ignore tracks and other copper, got: {picked:?}"
    );
    assert!(
        picked.iter().any(|c| c.kind == ItemKind::Pad || c.kind == ItemKind::Footprint),
        "expected pad or footprint at pad_pt, got: {picked:?}"
    );

    // Activate placement mode in EditorState.
    let select = SelectTool::new(selection.clone(), appearance.clone(), Default::default());
    let mut state = EditorState::with_default_tool(Box::new(select));
    state.activate_tool(Box::new(PlaceModeTool::new(selection.clone(), appearance.clone())), &snap);
    assert_eq!(state.tools.active_id(), Some(PLACE_MODE_TOOL_ID));

    // Clicking on a track away from any component/pad must ignore the track.
    let track_only_pt = snap
        .board
        .tracks
        .iter()
        .filter_map(|t| {
            let (a, b) = t.endpoints();
            let mid = Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
            let all_hits = pick(mid, 500_000, &ticad_edit::pick::Filter::all(), &appearance.get(), &snap);
            let place_hits = pick(mid, 500_000, &place_filter, &appearance.get(), &snap);
            if all_hits.iter().any(|c| c.kind == ItemKind::Track) && place_hits.is_empty() {
                Some(mid)
            } else {
                None
            }
        })
        .next()
        .expect("expected a track midpoint away from components");

    let step = drag(
        &mut state,
        track_only_pt,
        Point::new(track_only_pt.x + 1_000_000, track_only_pt.y),
        &snap,
    );
    assert!(step.commands.is_empty());
    assert!(selection.lock().unwrap().is_empty());

    // Single click-and-drag on the pad over the track selects and drags the owning component.
    let dx: Nm = 2_000_000;
    let dy: Nm = 1_500_000;
    let step = drag(
        &mut state,
        pad_pt,
        Point::new(pad_pt.x + dx, pad_pt.y + dy),
        &snap,
    );
    assert!(
        selection.lock().unwrap().contains(&fp.uuid),
        "clicking and dragging a pad in placement mode must select the owning component"
    );
    assert_eq!(step.commands.len(), 1);
    let cmd = &step.commands[0];
    assert_eq!(cmd.id, "place.move");
    assert_eq!(cmd.params.str("reference"), Some(fp.reference.as_str()));
    assert_eq!(cmd.params.get("x"), Some(&Value::Length(fp.pos.x + dx)));
    assert_eq!(cmd.params.get("y"), Some(&Value::Length(fp.pos.y + dy)));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "place.move failed: {}", reply.text);
    let moved_snap = engine.snapshot().unwrap();
    let moved_fp = moved_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == fp.reference)
        .unwrap();
    assert_eq!(moved_fp.pos, Point::new(fp.pos.x + dx, fp.pos.y + dy));

    // Context menu model in placement mode holds placement commands only.
    let real_menu = place_tool.context_menu(&reg, Some("footprint"), &["footprint"]);
    assert!(
        !real_menu.items.is_empty(),
        "expected placement commands in context menu"
    );
    assert!(
        real_menu.items.iter().all(|i| {
            i.id.starts_with("place.")
                || i.id.starts_with("component.")
                || i.id.starts_with("align.")
                || i.id.starts_with("array.")
        }),
        "expected placement commands only in placement mode context menu, got: {:?}",
        real_menu.items.iter().map(|i| &i.id).collect::<Vec<_>>()
    );
    assert!(
        real_menu.items.iter().all(|i| !i.id.starts_with("route.") && !i.id.starts_with("via.")),
        "routing/via commands must not appear in placement mode context menu"
    );

    // Also verify with an explicit mixed registry of placement and routing commands.
    let mut custom_reg = Registry::new();
    let mut pm = CommandSpec::new("place.move", "Move component");
    pm.context = Some(ContextSpec {
        cursor_kinds: vec!["footprint".into()],
        ..Default::default()
    });
    custom_reg.register(pm, Box::new(|_, _| Reply::text("ok"))).unwrap();

    let mut pf = CommandSpec::new("place.flip", "Flip component");
    pf.context = Some(ContextSpec {
        selection_kinds: vec!["footprint".into()],
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    custom_reg.register(pf, Box::new(|_, _| Reply::text("ok"))).unwrap();

    let mut rd = CommandSpec::new("route.drag", "Drag track");
    rd.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    custom_reg.register(rd, Box::new(|_, _| Reply::text("ok"))).unwrap();

    let mut rw = CommandSpec::new("route.width", "Track width");
    rw.context = Some(ContextSpec {
        cursor_kinds: vec!["track".into()],
        ..Default::default()
    });
    custom_reg.register(rw, Box::new(|_, _| Reply::text("ok"))).unwrap();

    let custom_menu = place_tool.context_menu(&custom_reg, Some("footprint"), &["footprint"]);
    let custom_ids: Vec<&str> = custom_menu.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(custom_ids, vec!["place.flip", "place.move"]);
}

#[test]
fn placement_mode_single_click_selects_component_without_dragging() {
    let (_dir, _engine, snap) = open_corpus_copy("click_only");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), Default::default());
    let mut state = EditorState::with_default_tool(Box::new(select));
    state.activate_tool(
        Box::new(PlaceModeTool::new(selection.clone(), appearance.clone())),
        &snap,
    );

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked && !f.pads.is_empty())
        .expect("expected unlocked footprint with pads");
    let step = click(&mut state, fp.pads[0].pos, Modifiers::NONE, &snap);
    assert!(step.commands.is_empty());
    assert_eq!(selection.lock().unwrap().items(), std::slice::from_ref(&fp.uuid));
}

#[test]
fn placement_mode_escape_cancels_drag_then_exits_tool() {
    let (_dir, _engine, snap) = open_corpus_copy("esc_cancel");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), Default::default());
    let mut state = EditorState::with_default_tool(Box::new(select));
    state.activate_tool(
        Box::new(PlaceModeTool::new(selection.clone(), appearance.clone())),
        &snap,
    );

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked && !f.pads.is_empty())
        .expect("expected unlocked footprint with pads");
    let start = fp.pads[0].pos;
    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::new(start.x + 2_000_000, start.y),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(state.tools.operation_in_progress());

    // First Escape cancels the drag while staying in placement mode.
    state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(!state.tools.operation_in_progress());
    assert_eq!(state.tools.active_id(), Some(PLACE_MODE_TOOL_ID));

    // Second Escape when idle exits placement mode back to SelectTool.
    state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(state.tools.active_id(), Some("select"));
}

#[test]
fn placement_mode_multi_component_drag_moves_all_selected() {
    let (_dir, _engine, snap) = open_corpus_copy("multi_drag");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), Default::default());
    let mut state = EditorState::with_default_tool(Box::new(select));
    state.activate_tool(
        Box::new(PlaceModeTool::new(selection.clone(), appearance.clone())),
        &snap,
    );

    let fps: Vec<_> = snap
        .board
        .footprints
        .iter()
        .filter(|f| !f.locked && !f.pads.is_empty())
        .take(2)
        .cloned()
        .collect();
    assert_eq!(fps.len(), 2);

    click(&mut state, fps[0].pads[0].pos, Modifiers::NONE, &snap);
    click(
        &mut state,
        fps[1].pads[0].pos,
        Modifiers {
            shift: true,
            ctrl: false,
            alt: false,
        },
        &snap,
    );
    assert_eq!(selection.lock().unwrap().len(), 2);

    let start = fps[0].pads[0].pos;
    let step = drag(
        &mut state,
        start,
        Point::new(start.x + 1_000_000, start.y - 500_000),
        &snap,
    );
    assert_eq!(step.commands.len(), 2);
    assert!(step.commands.iter().all(|c| c.id == "place.move"));
}
