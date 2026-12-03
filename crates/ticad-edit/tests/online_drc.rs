//! Acceptance tests for online DRC mode during interactive edits (REQ_RUL_172, UIG-059).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::online_drc::{check_step, EditStep, StepOutcome};
use ticad_edit::{EditorState, RuleMode};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_online_drc_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self { path: p }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let _ = e.item_index();
    (dir, e)
}

fn params_mode(mode: &str) -> Params {
    let mut p = Params::new();
    p.0.insert("mode".into(), Value::Text(mode.into()));
    p
}

fn board_with_foreign_track() -> Snapshot {
    let mut b = Board::new();
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 10.0),
            b: Point::mm(20.0, 10.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        uuid: "trk-foreign".into(),
        locked: false,
    });
    let idx = Arc::new(CopperIndex::build(&b));
    Snapshot::new(1, Arc::new(b)).with_part(1, ticad_core::snapshot::Part::Index(idx))
}

// req: REQ_RUL_172
#[test]
fn req_rul_172_block_highlight_or_ignore_violating_edits() {
    let snap = board_with_foreign_track();

    // A violating route step: Net 2 track crossing Net 1 track at (15, 10).
    let violating_route = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::mm(15.0, 5.0),
        end: Point::mm(15.0, 15.0),
        width: 250_000,
    };

    // 1. Block mode: rejected with the blocking item and furthest legal point.
    match check_step(RuleMode::Block, &violating_route, &snap) {
        StepOutcome::Reject { blocker, furthest } => {
            assert!(blocker.item.is_some(), "expected blocking item reference");
            assert!(!blocker.rule.is_empty());
            assert!(blocker.required > blocker.actual);
            let reason = blocker.format_reason();
            assert!(!reason.contains('\n'), "UIG-059 reason must be one line: {reason}");
            let pt = furthest.expect("route step should report furthest legal point");
            assert!(
                pt.y < Point::mm(15.0, 10.0).y,
                "furthest point must stop before foreign track"
            );
        }
        other => panic!("expected Reject under Block mode, got {other:?}"),
    }

    // 2. Highlight mode: accepted and marked with violations to highlight.
    match check_step(RuleMode::Highlight, &violating_route, &snap) {
        StepOutcome::AllowWithViolations { violations } => {
            assert!(!violations.is_empty(), "expected at least one violation to highlight");
            assert!(violations[0].item.is_some());
        }
        other => panic!("expected AllowWithViolations under Highlight mode, got {other:?}"),
    }

    // 3. Ignore mode: accepted silently with no violations.
    match check_step(RuleMode::Ignore, &violating_route, &snap) {
        StepOutcome::Allow => {}
        other => panic!("expected Allow under Ignore mode, got {other:?}"),
    }

    // 4. Clean (non-violating) step is allowed cleanly in all modes, including Block.
    let clean_route = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::mm(30.0, 5.0),
        end: Point::mm(30.0, 15.0),
        width: 250_000,
    };
    assert_eq!(check_step(RuleMode::Block, &clean_route, &snap), StepOutcome::Allow);
    assert_eq!(
        check_step(RuleMode::Highlight, &clean_route, &snap),
        StepOutcome::Allow
    );
    assert_eq!(check_step(RuleMode::Ignore, &clean_route, &snap), StepOutcome::Allow);
}

#[test]
fn drc_online_mode_command_switches_session_mode() {
    let reg = registry();
    let mut eng = Engine::new();
    let mut ed = EditorState::new();
    ed.attach_online_drc(reg.online_drc());

    let snap = board_with_foreign_track();
    let violating_route = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::mm(15.0, 5.0),
        end: Point::mm(15.0, 15.0),
        width: 250_000,
    };

    // Default is Highlight.
    assert_eq!(reg.online_drc().get(), RuleMode::Highlight);
    assert_eq!(ed.rule_mode(), RuleMode::Highlight);
    assert!(matches!(
        ed.check_step(&violating_route, &snap),
        StepOutcome::AllowWithViolations { .. }
    ));

    let r = reg.invoke(&mut eng, "drc.online_mode", params_mode("block"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.online_drc().get(), RuleMode::Block);
    assert_eq!(ed.rule_mode(), RuleMode::Block);
    assert!(matches!(
        ed.check_step(&violating_route, &snap),
        StepOutcome::Reject { .. }
    ));

    let r = reg.invoke(&mut eng, "drc.online_mode", params_mode("ignore"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.online_drc().get(), RuleMode::Ignore);
    assert_eq!(ed.rule_mode(), RuleMode::Ignore);
    assert_eq!(ed.check_step(&violating_route, &snap), StepOutcome::Allow);

    let r = reg.invoke(&mut eng, "drc.online_mode", params_mode("highlight"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.online_drc().get(), RuleMode::Highlight);
    assert_eq!(ed.rule_mode(), RuleMode::Highlight);
    assert!(matches!(
        ed.check_step(&violating_route, &snap),
        StepOutcome::AllowWithViolations { .. }
    ));

    let bad = reg.invoke(&mut eng, "drc.online_mode", params_mode("bogus"));
    assert!(bad.is_error);
}

#[test]
fn move_and_placement_steps_checked_against_snapshot() {
    let (_dir, e) = open_corpus_copy("move_place");
    let ix = e.item_index().unwrap();
    let raw_snap = e.snapshot().unwrap();
    let snap = raw_snap.with_part(
        raw_snap.rev,
        ticad_core::snapshot::Part::Index(ix.copper_arc()),
    );

    // Pick an existing footprint with a pad on a non-zero net, and clone it at the same spot
    // with a different net so placing it collides with the existing pad.
    let (fp_idx, pad_idx, mut fp) = snap
        .board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(fi, f)| {
            f.pads
                .iter()
                .enumerate()
                .find(|(_, p)| p.net != NetId::NONE)
                .map(|(pi, _)| (fi, pi, f.clone()))
        })
        .expect("corpus board has a footprint with a netted pad");

    fp.pads[pad_idx].net = NetId(fp.pads[pad_idx].net.0 + 999);

    let place = EditStep::PlaceFootprint {
        footprint: Box::new(fp),
    };
    let ed = EditorState::new();
    ed.set_rule_mode(RuleMode::Block);
    assert!(matches!(ed.check_step(&place, &snap), StepOutcome::Reject { .. }));

    ed.set_rule_mode(RuleMode::Highlight);
    assert!(matches!(
        ed.check_step(&place, &snap),
        StepOutcome::AllowWithViolations { .. }
    ));

    ed.set_rule_mode(RuleMode::Ignore);
    assert_eq!(ed.check_step(&place, &snap), StepOutcome::Allow);

    // Move step: moving an item by zero delta ignores its own pre-move geometry.
    let self_move = EditStep::Move {
        items: vec![ItemRef::Pad {
            fp: fp_idx as u32,
            pad: pad_idx as u32,
        }],
        delta: Point::new(0 as Nm, 0 as Nm),
    };
    assert_eq!(check_step(RuleMode::Block, &self_move, &snap), StepOutcome::Allow);
}

#[test]
fn no_index_snapshot_still_enforces_block_and_highlight() {
    // 1. Bare Snapshot without Part::Index (e.g. right after an edit before index publication).
    let mut b = Board::new();
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 10.0),
            b: Point::mm(20.0, 10.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        uuid: "trk-foreign".into(),
        locked: false,
    });
    let bare_snap = Snapshot::new(1, Arc::new(b));
    assert!(bare_snap.index().is_none());

    let violating_route = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::mm(15.0, 5.0),
        end: Point::mm(15.0, 15.0),
        width: 250_000,
    };
    match check_step(RuleMode::Block, &violating_route, &bare_snap) {
        StepOutcome::Reject { blocker, furthest } => {
            assert!(blocker.item.is_some());
            let pt = furthest.expect("route step should report furthest legal point");
            assert!(pt.y < Point::mm(15.0, 10.0).y);
        }
        other => panic!("expected Reject under Block mode without index, got {other:?}"),
    }
    assert!(matches!(
        check_step(RuleMode::Highlight, &violating_route, &bare_snap),
        StepOutcome::AllowWithViolations { .. }
    ));
    assert_eq!(
        check_step(RuleMode::Ignore, &violating_route, &bare_snap),
        StepOutcome::Allow
    );

    let clean_route = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::mm(30.0, 5.0),
        end: Point::mm(30.0, 15.0),
        width: 250_000,
    };
    assert_eq!(
        check_step(RuleMode::Block, &clean_route, &bare_snap),
        StepOutcome::Allow
    );

    // 2. Bare Engine::snapshot() on a corpus board (no Part::Index attached) checks pads too.
    let dir = TempDir::new("no_index_corpus");
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let raw_snap = e.snapshot().unwrap();
    assert!(raw_snap.index().is_none());

    let (fp_idx, pad_idx, mut fp) = raw_snap
        .board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(fi, f)| {
            f.pads
                .iter()
                .enumerate()
                .find(|(_, p)| p.net != NetId::NONE)
                .map(|(pi, _)| (fi, pi, f.clone()))
        })
        .expect("corpus board has a footprint with a netted pad");
    fp.pads[pad_idx].net = NetId(fp.pads[pad_idx].net.0 + 999);

    let place = EditStep::PlaceFootprint {
        footprint: Box::new(fp),
    };
    assert!(matches!(
        check_step(RuleMode::Block, &place, &raw_snap),
        StepOutcome::Reject { .. }
    ));
    assert!(matches!(
        check_step(RuleMode::Highlight, &place, &raw_snap),
        StepOutcome::AllowWithViolations { .. }
    ));

    let self_move = EditStep::Move {
        items: vec![ItemRef::Pad {
            fp: fp_idx as u32,
            pad: pad_idx as u32,
        }],
        delta: Point::new(0 as Nm, 0 as Nm),
    };
    assert_eq!(
        check_step(RuleMode::Block, &self_move, &raw_snap),
        StepOutcome::Allow
    );
}
