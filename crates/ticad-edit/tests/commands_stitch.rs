//! Integration tests for `via.stitch`, `via.stitch_edit`, `via.stitch_remove`, and
//! stage 1 group commands on stitching groups (T2.491, REQ_RTE_118, REQ_RTE_121).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_cmd_stitch_{}_{}_{}",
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

fn copy_corpus_board(tag: &str, name: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards").join(name))
        .find(|p| p.is_dir())
        .unwrap_or_else(|| panic!("corpus board '{name}' not found"));
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join(format!("{name}.kicad_pcb"));
    (dir, board)
}

fn call(e: &mut Engine, id: &str, p: Params) -> Reply {
    let r = e.invoke(id, p);
    assert!(!r.is_error, "{id} failed: {}", r.text);
    r
}

// req: REQ_RTE_121
#[test]
fn via_stitch_group_select_move_edit_and_remove_via_commands() {
    let (_dir, board_path) = copy_corpus_board("stitch", "pic_programmer");
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    engine.set_dispatch(reg.clone());

    let initial_vias = engine.board().unwrap().vias.len();

    // 1. Place stitching vias via `via.stitch` (runs as a job, waited synchronously).
    call(
        &mut engine,
        "via.stitch",
        Params::new()
            .text("area", "board")
            .text("net", "GND")
            .with("pitch", Value::Length(4_000_000)),
    );

    let (group_name, stitched_members) = {
        let b = engine.board().unwrap();
        let gen_obj = b
            .generated
            .iter()
            .find(|g| g.kind == "via_stitch")
            .expect("via_stitch generated object");
        let grp = b
            .groups
            .iter()
            .find(|g| g.name == gen_obj.name)
            .expect("stitch group");
        assert!(!grp.members.is_empty());
        assert_eq!(b.vias.len(), initial_vias + grp.members.len());
        (grp.name.clone(), grp.members.clone())
    };

    // 2. Select all stitching vias together with `select.group`.
    call(
        &mut engine,
        "select.group",
        Params::new().text("group", &group_name),
    );
    let selected = reg.selection().items();
    assert_eq!(selected.len(), stitched_members.len());
    for m in &stitched_members {
        assert!(selected.contains(m));
    }

    // 3. Move the group as a whole with `group.move`.
    let before_positions: Vec<_> = stitched_members
        .iter()
        .map(|u| {
            engine
                .board()
                .unwrap()
                .vias
                .iter()
                .find(|v| &v.uuid == u)
                .unwrap()
                .pos
        })
        .collect();
    call(
        &mut engine,
        "group.move",
        Params::new()
            .text("target", &group_name)
            .with("dx", Value::Length(500_000))
            .with("dy", Value::Length(-500_000)),
    );
    for (u, old) in stitched_members.iter().zip(before_positions.iter()) {
        let new_pos = engine
            .board()
            .unwrap()
            .vias
            .iter()
            .find(|v| &v.uuid == u)
            .unwrap()
            .pos;
        assert_eq!(new_pos.x, old.x + 500_000);
        assert_eq!(new_pos.y, old.y - 500_000);
    }

    // 4. Edit pitch & via_size and regenerate with `via.stitch_edit`.
    call(
        &mut engine,
        "via.stitch_edit",
        Params::new()
            .text("group", &group_name)
            .with("pitch", Value::Length(3_000_000))
            .with("via_size", Value::Length(750_000)),
    );
    {
        let b = engine.board().unwrap();
        let grp = b
            .groups
            .iter()
            .find(|g| g.name == group_name)
            .expect("group still present");
        assert!(grp.members.len() > stitched_members.len());
        for m in &grp.members {
            let v = b.vias.iter().find(|v| &v.uuid == m).unwrap();
            assert_eq!(v.size, 750_000);
        }
    }

    // 5. Remove as a whole with `via.stitch_remove`, then undo restores.
    call(
        &mut engine,
        "via.stitch_remove",
        Params::new().text("group", &group_name),
    );
    {
        let b = engine.board().unwrap();
        assert_eq!(b.vias.len(), initial_vias);
        assert!(b.groups.iter().all(|g| g.name != group_name));
        assert!(b.generated.iter().all(|g| g.name != group_name));
    }
    engine.undo().unwrap();
    {
        let b = engine.board().unwrap();
        assert!(b.vias.len() > initial_vias);
        assert!(b.groups.iter().any(|g| g.name == group_name));
    }
}
