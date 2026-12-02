//! Tests for `ticad_engine::clipboard::copy` (T2.402, REQ_UI_168).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_engine::{clipboard, Engine};
use ticad_model::read::from_sexpr;

fn corpus(name: &str) -> PathBuf {
    let rel = format!("corpus/boards/{name}/{name}.kicad_pcb");
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(&rel))
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("corpus board {name} not found"))
}

struct TempBoard {
    dir: PathBuf,
    file: PathBuf,
}

impl TempBoard {
    fn copy_of(name: &str) -> TempBoard {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_clipboard_copy_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join(format!("{name}.kicad_pcb"));
        std::fs::copy(corpus(name), &file).expect("copy corpus board");
        TempBoard { dir, file }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

// req: REQ_UI_168
#[test]
fn req_ui_168_copy_gives_parseable_board_text() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    let snap = e.snapshot().unwrap();
    let b = &snap.board;

    let fp = b.footprints.iter().find(|f| !f.pads.is_empty()).expect("footprint with pads");
    let tr = b.tracks.iter().next().expect("track");
    let via = b.vias.iter().next().expect("via");

    let sel = vec![fp.uuid.clone(), tr.uuid.clone(), via.uuid.clone()];
    let text = clipboard::copy(&snap, &sel);

    assert!(text.starts_with("(kicad_pcb"), "clipboard must be kicad_pcb text");
    assert!(!text.contains(&tb.dir.display().to_string()), "must not contain temp dir path");

    let tree = ticad_sexpr::parse(&text).expect("clipboard text must parse as s-expression");
    let parsed = from_sexpr(&tree).expect("clipboard tree must parse as Board");

    assert_eq!(parsed.footprints.len(), 1);
    assert_eq!(parsed.tracks.len(), 1);
    assert_eq!(parsed.vias.len(), 1);
    assert_eq!(parsed.footprints[0].uuid, fp.uuid);
    assert_eq!(parsed.footprints[0].reference, fp.reference);
    assert_eq!(parsed.footprints[0].value, fp.value);
    assert_eq!(parsed.footprints[0].pads.len(), fp.pads.len());
    for (p_got, p_exp) in parsed.footprints[0].pads.iter().zip(fp.pads.iter()) {
        assert_eq!(p_got.number, p_exp.number);
        assert_eq!(parsed.net_name(p_got.net), b.net_name(p_exp.net));
    }
    assert_eq!(parsed.tracks[0].uuid, tr.uuid);
    assert_eq!(parsed.tracks[0].geom, tr.geom);
    assert_eq!(parsed.tracks[0].width, tr.width);
    assert_eq!(parsed.tracks[0].layer, tr.layer);
    assert_eq!(parsed.net_name(parsed.tracks[0].net), b.net_name(tr.net));

    assert_eq!(parsed.vias[0].uuid, via.uuid);
    assert_eq!(parsed.vias[0].pos, via.pos);
    assert_eq!(parsed.vias[0].size, via.size);
    assert_eq!(parsed.vias[0].drill, via.drill);
    assert_eq!(parsed.net_name(parsed.vias[0].net), b.net_name(via.net));
}

#[test]
fn copy_is_deterministic() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    let snap = e.snapshot().unwrap();
    let b = &snap.board;

    let sel = vec![
        b.footprints[0].uuid.clone(),
        b.footprints[1].uuid.clone(),
        b.tracks[0].uuid.clone(),
        b.vias[0].uuid.clone(),
    ];
    let first = clipboard::copy(&snap, &sel);
    let second = clipboard::copy(&snap, &sel);
    assert_eq!(first, second);

    let mut rev = sel.clone();
    rev.reverse();
    let third = clipboard::copy(&snap, &rev);
    assert_eq!(first, third);
}

#[test]
fn copy_prunes_unselected_group_members() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();

    let (fp0_uuid, fp1_uuid) = {
        let b = e.board().unwrap();
        (b.footprints[0].uuid.clone(), b.footprints[1].uuid.clone())
    };
    let group_uuid = "11111111-2222-4333-8444-555555555555".to_owned();
    e.apply(vec![ticad_core::ops::Op::Add(ticad_model::item::Item::Group(
        ticad_model::group::Group {
            name: "G1".to_owned(),
            uuid: group_uuid.clone(),
            members: vec![fp0_uuid.clone(), fp1_uuid.clone()],
        },
    ))])
    .unwrap();

    let snap = e.snapshot().unwrap();
    let text = clipboard::copy(&snap, &[group_uuid.clone(), fp0_uuid.clone()]);
    assert!(!text.contains(&fp1_uuid), "unselected member UUID must not appear in clipboard text");

    let tree = ticad_sexpr::parse(&text).expect("clipboard text must parse");
    let parsed = from_sexpr(&tree).expect("clipboard tree must parse as Board");
    assert_eq!(parsed.groups.len(), 1);
    assert_eq!(parsed.groups[0].uuid, group_uuid);
    assert_eq!(parsed.groups[0].members, vec![fp0_uuid]);
}

#[test]
fn copy_omits_footprint_model_paths() {
    let tb = TempBoard::copy_of("pic_programmer");
    let raw = std::fs::read_to_string(&tb.file).unwrap();
    let needle = "(footprint ";
    let idx = raw.find(needle).expect("footprint in pic_programmer");
    // Insert a 3D model node with an absolute user path right before the closing paren of the board?
    // Better: insert inside the first footprint right after `(footprint "..."`.
    let after_head = raw[idx..].find('\n').map(|o| idx + o + 1).expect("footprint newline");
    let mut with_model = String::with_capacity(raw.len() + 128);
    with_model.push_str(&raw[..after_head]);
    with_model.push_str("    (model \"/home/alice/models/part.step\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))\n");
    with_model.push_str(&raw[after_head..]);
    std::fs::write(&tb.file, with_model).unwrap();

    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    let snap = e.snapshot().unwrap();
    let fp_uuid = snap.board.footprints[0].uuid.clone();

    let text = clipboard::copy(&snap, std::slice::from_ref(&fp_uuid));
    assert!(!text.contains("/home/alice"), "clipboard must not carry absolute model paths");
    assert!(!text.contains("alice"), "clipboard must not carry user names from model paths");
    assert!(!text.contains("part.step"), "clipboard must omit unmodeled 3D model nodes");

    let tree = ticad_sexpr::parse(&text).expect("clipboard text must parse");
    let parsed = from_sexpr(&tree).expect("clipboard tree must parse as Board");
    assert_eq!(parsed.footprints.len(), 1);
    assert_eq!(parsed.footprints[0].uuid, fp_uuid);
}
