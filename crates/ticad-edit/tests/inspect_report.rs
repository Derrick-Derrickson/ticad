use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_inspect_report_{}_{}_{}",
            std::process::id(),
            tag,
            N.fetch_add(1, Ordering::Relaxed)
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

fn open_board(tag: &str) -> (TempDir, Engine, Arc<ticad_edit::Registry>) {
    let (dir, board_path) = copy_corpus_board(tag);
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, engine, reg)
}

// req: REQ_UI_144
#[test]
fn req_ui_144_object_report_covers_geometry_layer_net_rules_connectivity() {
    let (_dir, mut engine, reg) = open_board("req_ui_144");

    // Pick a track with a non-empty net so geometry, layer, net, rules and connectivity are all present.
    let (track_uuid, track_layer, track_net, track_mid) = {
        let b = engine.board().unwrap();
        let t = b
            .tracks
            .iter()
            .find(|t| !b.net_name(t.net).is_empty())
            .expect("corpus board should have a net-bearing track");
        let mid = match t.geom {
            ticad_model::TrackGeom::Segment { a, b } => {
                ticad_model::Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
            }
            ticad_model::TrackGeom::Arc { mid, .. } => mid,
        };
        (t.uuid.clone(), t.layer, b.net_name(t.net).to_owned(), mid)
    };

    // Select the track via select.set, then invoke `inspect.report` with no arguments.
    let sel_reply = engine.invoke("select.set", Params::new().text("items", &track_uuid));
    assert!(!sel_reply.is_error, "select.set failed: {}", sel_reply.text);

    let reply = engine.invoke("inspect.report", Params::new());
    assert!(!reply.is_error, "inspect.report failed: {}", reply.text);
    let report = &reply.text;

    // 1. Identity & Geometry (with UIG-124/126 mm 4-decimal readout + space before unit).
    assert!(report.contains(&track_uuid), "report missing UUID:\n{report}");
    assert!(report.contains("[Geometry]"), "report missing [Geometry] section:\n{report}");
    assert!(report.contains("Width:"), "report missing Width:\n{report}");
    assert!(report.contains("Length:"), "report missing Length:\n{report}");
    assert!(report.contains(" mm"), "report missing UIG-124 space before unit:\n{report}");

    // 2. Layer.
    assert!(report.contains("[Layers]"), "report missing [Layers] section:\n{report}");
    assert!(
        report.contains(&track_layer.name()),
        "report missing layer {}:\n{report}",
        track_layer.name()
    );

    // 3. Net & overlap with engine `net` reply.
    assert!(report.contains("[Net]"), "report missing [Net] section:\n{report}");
    assert!(report.contains(&track_net), "report missing net {track_net}:\n{report}");
    let net_reply = engine.net(&track_net).expect("engine.net");
    for line in net_reply.lines().filter(|l| !l.trim().is_empty()) {
        assert!(
            report.contains(line),
            "report should contain engine.net line '{line}':\n{report}"
        );
    }

    // 4. Resolved rule values.
    assert!(report.contains("[Rules]"), "report missing [Rules] section:\n{report}");
    assert!(
        report.contains("Resolved Clearance:"),
        "report missing Resolved Clearance:\n{report}"
    );

    // 5. Probe overlap with `query.probe` / tl `?p` / MCP `probe`.
    assert!(report.contains("[Probe]"), "report missing [Probe] section:\n{report}");
    let probe_reply = engine
        .probe(track_mid, Some(track_layer), 0)
        .expect("engine.probe");
    for line in probe_reply.lines().filter(|l| !l.trim().is_empty()) {
        assert!(
            report.contains(line),
            "report should contain engine.probe line '{line}':\n{report}"
        );
    }

    // 6. Connectivity.
    assert!(
        report.contains("[Connectivity]"),
        "report missing [Connectivity] section:\n{report}"
    );
    assert!(
        report.contains("Connected cluster items:"),
        "report missing connected cluster count:\n{report}"
    );
    assert!(
        report.contains("Dangling:"),
        "report missing dangling status:\n{report}"
    );

    // Also test a footprint (with U1) and a pad (U1.1) via explicit `item` parameter.
    let fp_reply = engine.invoke("inspect.report", Params::new().text("item", "U1"));
    assert!(!fp_reply.is_error, "inspect.report U1 failed: {}", fp_reply.text);
    assert!(fp_reply.text.contains("footprint"));
    assert!(fp_reply.text.contains("[Geometry]"));
    assert!(fp_reply.text.contains("[Layers]"));

    let pad_reply = engine.invoke("inspect.report", Params::new().text("item", "U1.1"));
    assert!(!pad_reply.is_error, "inspect.report U1.1 failed: {}", pad_reply.text);
    assert!(pad_reply.text.contains("pad"));
    assert!(pad_reply.text.contains("[Rules]"));
    assert!(pad_reply.text.contains("[Connectivity]"));

    // Command is declared read-only.
    let spec = reg.get("inspect.report").expect("inspect.report spec");
    assert!(spec.read_only, "inspect.report must be read_only");
}

// req: REQ_UI_145
#[test]
fn req_ui_145_copy_report_to_clipboard() {
    let (_dir, mut engine, reg) = open_board("req_ui_145");

    let rev_before = engine.snapshot().unwrap().rev;
    let hist_before = engine.s_mut().unwrap().history().len();

    let sel_reply = engine.invoke("select.set", Params::new().text("items", "U1"));
    assert!(!sel_reply.is_error, "select.set failed: {}", sel_reply.text);

    let report_reply = engine.invoke("inspect.report", Params::new());
    assert!(!report_reply.is_error, "inspect.report failed: {}", report_reply.text);

    let copy_reply = engine.invoke("inspect.report_copy", Params::new());
    assert!(!copy_reply.is_error, "inspect.report_copy failed: {}", copy_reply.text);
    assert!(!copy_reply.text.is_empty(), "copied report must not be empty");
    assert_eq!(
        copy_reply.text, report_reply.text,
        "inspect.report_copy must return the exact same text as inspect.report"
    );

    // Must not modify board state or history.
    assert_eq!(engine.snapshot().unwrap().rev, rev_before);
    assert_eq!(engine.s_mut().unwrap().history().len(), hist_before);

    let spec = reg.get("inspect.report_copy").expect("inspect.report_copy spec");
    assert!(spec.read_only, "inspect.report_copy must be read_only");
}

#[test]
fn inspect_report_selection_errors_and_unit_formatting() {
    let (_dir, mut engine, reg) = open_board("errors_units");

    // Nothing selected -> error.
    let empty_reply = engine.invoke("inspect.report", Params::new());
    assert!(empty_reply.is_error, "expected error when nothing is selected");

    // Two objects selected -> error.
    let (u0, u1) = {
        let b = engine.board().unwrap();
        (b.footprints[0].uuid.clone(), b.footprints[1].uuid.clone())
    };
    let sel = engine.invoke(
        "select.set",
        Params::new().text("items", &format!("{u0} {u1}")),
    );
    assert!(!sel.is_error);
    let multi_reply = engine.invoke("inspect.report", Params::new());
    assert!(multi_reply.is_error, "expected error when 2 objects selected");

    // Switch units to mil and verify UIG-124/126 formatting (2 decimals, space before mil).
    reg.units()
        .set(ticad_edit::DisplayUnits::new(ticad_model::numeric::LengthUnit::Mil, 2));
    let mil_reply = engine.invoke("inspect.report", Params::new().text("item", "U1"));
    assert!(!mil_reply.is_error, "{}", mil_reply.text);
    assert!(
        mil_reply.text.contains(" mil"),
        "expected ' mil' unit formatting:\n{}",
        mil_reply.text
    );
    assert!(
        mil_reply.text.contains("°"),
        "expected degree symbol '°' in orientation:\n{}",
        mil_reply.text
    );
}
