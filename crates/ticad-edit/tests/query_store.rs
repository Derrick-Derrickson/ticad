//! Acceptance tests for query history and saved queries (T2.108, REQ_UI_153, ARCH_QUERY_001).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::query_store::{QueryScope, QueryStore, DEFAULT_HISTORY_LIMIT};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_query_store_{prefix}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Registry) {
    let src = ticad_testkit::corpus(name);
    let tmp = TempDir::new(name);
    let dst = tmp.0.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).expect("copy corpus board");
    let pro_src = src.with_extension("kicad_pro");
    if pro_src.exists() {
        std::fs::copy(&pro_src, dst.with_extension("kicad_pro")).ok();
    }
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    engine.open(&dst).expect("open copied corpus board");
    (tmp, engine, reg)
}

// req: REQ_UI_153
#[test]
fn req_ui_153_query_history_save_and_reload() {
    let (_board_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let user_tmp = TempDir::new("user_queries");
    let user_dir = user_tmp.0.join("queries");
    reg.query_store()
        .attach_user_dir(user_dir.clone())
        .expect("attach user query dir");

    let snap = engine.snapshot().expect("snapshot");
    let total_tracks = snap.board.tracks.len();
    let total_vias = snap.board.vias.len();
    assert!(total_tracks > 0);
    assert!(total_vias > 0);

    // 1. Running queries records de-duplicated history (most recent first).
    let r = reg.invoke(
        &mut engine,
        "select.query",
        Params::new().text("expr", "Type == 'Track'"),
    );
    assert!(!r.is_error, "select.query failed: {}", r.text);

    let r = reg.invoke(
        &mut engine,
        "filter.query",
        Params::new().text("expr", "Type == 'Via'"),
    );
    assert!(!r.is_error, "filter.query failed: {}", r.text);

    // Re-running an earlier query moves it to the front without duplicating it.
    let r = reg.invoke(
        &mut engine,
        "select.query",
        Params::new().text("expr", "Type == 'Track'"),
    );
    assert!(!r.is_error, "re-run select.query failed: {}", r.text);

    assert_eq!(
        reg.query_store().history(),
        vec![
            "Type == 'Track'".to_string(),
            "Type == 'Via'".to_string()
        ]
    );

    // History is bounded.
    let mut bounded = QueryStore::with_history_limit(3);
    for i in 0..5 {
        bounded.record_history(&format!("Type == 'Item{i}'"));
    }
    assert_eq!(bounded.history().len(), 3);
    assert_eq!(
        bounded.history(),
        &[
            "Type == 'Item4'".to_string(),
            "Type == 'Item3'".to_string(),
            "Type == 'Item2'".to_string(),
        ]
    );
    assert_eq!(DEFAULT_HISTORY_LIMIT, 50);

    // 2. Save from history (`query.save NAME` without `expr`) writes a human-editable .qfnd text file.
    let r = reg.invoke(&mut engine, "query.save", Params::new().text("name", "last_tracks"));
    assert!(!r.is_error, "query.save from history failed: {}", r.text);
    let qfnd_path = user_dir.join("last_tracks.qfnd");
    assert!(qfnd_path.exists(), "expected {} to exist", qfnd_path.display());
    let file_text = std::fs::read_to_string(&qfnd_path).expect("read .qfnd");
    assert!(
        file_text.contains("Type == 'Track'"),
        "expected saved query text in .qfnd, got:\n{file_text}"
    );

    // Edit the .qfnd file by hand as a user would, and reload into a fresh registry.
    std::fs::write(
        &qfnd_path,
        "# User-edited query file\nType == 'Via'\n",
    )
    .expect("hand-edit .qfnd");

    let reg_reloaded = ticad_edit::commands::registry();
    reg_reloaded
        .query_store()
        .attach_user_dir(user_dir.clone())
        .expect("reload user query dir");

    // History also survived reload.
    assert_eq!(
        reg_reloaded.query_store().history(),
        vec![
            "Type == 'Track'".to_string(),
            "Type == 'Via'".to_string()
        ]
    );

    // Running the reloaded query uses the hand-edited expression.
    let r = reg_reloaded.invoke(
        &mut engine,
        "query.run",
        Params::new().text("name", "last_tracks"),
    );
    assert!(!r.is_error, "query.run failed: {}", r.text);
    assert_eq!(reg_reloaded.selection().len(), total_vias);

    // 3. Project-level saved query lives in the project file (ticad.toml) and reloads.
    let r = reg_reloaded.invoke(
        &mut engine,
        "query.save",
        Params::new()
            .text("name", "proj_tracks")
            .text("expr", "Type == 'Track'")
            .text("scope", "project"),
    );
    assert!(!r.is_error, "query.save project failed: {}", r.text);

    let board_path = engine.board_path().expect("board path");
    let toml_path = board_path.parent().unwrap().join("ticad.toml");
    assert!(toml_path.exists(), "expected ticad.toml to exist");
    let toml_text = std::fs::read_to_string(&toml_path).expect("read ticad.toml");
    assert!(
        toml_text.contains("[queries]") && toml_text.contains("proj_tracks"),
        "expected [queries] proj_tracks in ticad.toml, got:\n{toml_text}"
    );

    // Fresh engine + registry on the same board sees the project-level query.
    let mut engine2 = Engine::new();
    engine2.open(&board_path).expect("reopen board");
    let reg2 = ticad_edit::commands::registry();
    let list = reg2
        .query_store()
        .list_all(Some(&board_path))
        .expect("list_all");
    assert!(list
        .iter()
        .any(|e| e.name == "proj_tracks" && e.scope == QueryScope::Project));

    let r = reg2.invoke(
        &mut engine2,
        "query.run",
        Params::new().text("name", "proj_tracks"),
    );
    assert!(!r.is_error, "query.run project failed: {}", r.text);
    assert_eq!(reg2.selection().len(), total_tracks);

    // 4. Delete both user-level and project-level saved queries.
    let r = reg_reloaded.invoke(
        &mut engine,
        "query.delete",
        Params::new().text("name", "last_tracks").text("scope", "user"),
    );
    assert!(!r.is_error, "query.delete user failed: {}", r.text);
    assert!(!qfnd_path.exists(), "expected .qfnd file to be removed");

    let r = reg2.invoke(
        &mut engine2,
        "query.delete",
        Params::new().text("name", "proj_tracks").text("scope", "project"),
    );
    assert!(!r.is_error, "query.delete project failed: {}", r.text);

    let r = reg2.invoke(
        &mut engine2,
        "query.run",
        Params::new().text("name", "proj_tracks"),
    );
    assert!(r.is_error, "expected deleted project query to fail");
}
