//! Violation fixture helpers for DRC check tests.
//!
//! Provides [`expect_one`], [`expect_none`], and [`kicad_agrees`] for testing individual DRC
//! checks against synthetic boards (one violating, one just legal) and, when `ticad-bridge` is
//! installed, cross-checking item-level results against headless KiCad.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;
use ticad_drc::{describe, item_uuid, run_board, DrcOptions, Violation};
use ticad_model::Board;

/// KiCad stops reporting a violation type at `ERROR_LIMIT` (199); beyond that, only misses are
/// meaningful (mirrors `scripts/compare-drc.py`).
const KICAD_ERROR_LIMIT: usize = 199;

fn format_violations(board: &Board, vs: &[Violation]) -> String {
    vs.iter()
        .map(|v| {
            let items: Vec<String> = v.items.iter().map(|i| describe(board, *i)).collect();
            format!(
                "{} @ ({}, {}) layer={:?} req={:?} act={:?} [{}]",
                v.kind,
                v.pos.x,
                v.pos.y,
                v.layer,
                v.required,
                v.actual,
                items.join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n  ")
}

/// Run DRC on `board` and assert that `check_id` produces exactly one violation, returning it.
pub fn expect_one(check_id: &str, board: &Board) -> Violation {
    let mut matches: Vec<Violation> = run_board(board, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == check_id)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly 1 '{check_id}' violation, found {}:\n  {}",
        matches.len(),
        format_violations(board, &matches)
    );
    matches.remove(0)
}

/// Run DRC on `board` and assert that `check_id` produces zero violations.
pub fn expect_none(check_id: &str, board: &Board) {
    let matches: Vec<Violation> = run_board(board, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == check_id)
        .collect();
    assert!(
        matches.is_empty(),
        "expected 0 '{check_id}' violations, found {}:\n  {}",
        matches.len(),
        format_violations(board, &matches)
    );
}

struct TempBoardFiles {
    pcb: PathBuf,
}

impl TempBoardFiles {
    fn write_from_board(board: &Board) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let id = N.fetch_add(1, Ordering::Relaxed);
        let pcb = std::env::temp_dir().join(format!(
            "ticad_testkit_drc_{}_{id}.kicad_pcb",
            std::process::id()
        ));

        let copper = match board.copper_layers().0.count_ones() as usize {
            0 => 2,
            1 => 1,
            n if n % 2 == 1 => n + 1,
            n => n,
        };
        let tmpl = ticad_engine::structure::board_template(copper, &[])
            .expect("valid copper layer count for template");
        let orig_tree = ticad_sexpr::parse(&tmpl).expect("parse board template");
        let orig_board = ticad_model::read::from_sexpr(&orig_tree).expect("read template board");
        let tree = ticad_core::save::update_tree(&orig_tree, &orig_board, board);
        let text = ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal);
        std::fs::write(&pcb, text).expect("write temp .kicad_pcb");

        let classes = board.rules.netclasses();
        let net_to_class = board.rules.net_to_class();
        let pairs = &board.rules.clearance_pairs;
        if !classes.is_empty() || !net_to_class.is_empty() || !pairs.is_empty() {
            let name = pcb
                .with_extension("kicad_pro")
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut doc = ticad_core::netfile::new_project_doc(&name);
            doc = ticad_core::netfile::with_netclasses(doc, classes, net_to_class)
                .expect("encode netclasses");
            doc = ticad_core::netfile::with_clearance_pairs(doc, pairs)
                .expect("encode clearance pairs");
            let mut pro_text = serde_json::to_string_pretty(&doc).expect("serialize .kicad_pro");
            pro_text.push('\n');
            std::fs::write(pcb.with_extension("kicad_pro"), pro_text).expect("write temp .kicad_pro");
        }

        if !board.custom_rules.is_empty() {
            std::fs::write(pcb.with_extension("kicad_dru"), &board.custom_rules)
                .expect("write temp .kicad_dru");
        }

        Self { pcb }
    }

    fn path(&self) -> &Path {
        &self.pcb
    }
}

impl Drop for TempBoardFiles {
    fn drop(&mut self) {
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
            let _ = std::fs::remove_file(self.pcb.with_extension(ext));
        }
    }
}

fn kicad_violation_items(v: &Value) -> HashSet<String> {
    v["items"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .or_else(|| item["uuid"].as_str().map(str::to_owned))
                })
                .filter(|u| !u.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Run KiCad's DRC via `ticad-bridge` when it is installed and assert item-level agreement with
/// ticad's native DRC for `kind` (matching `scripts/compare-drc.py`).
///
/// Skips cleanly when `ticad-bridge` is not available.
pub fn kicad_agrees(board: &Board, kind: &str) {
    if !ticad_bridge::available() {
        return;
    }

    let tmp = TempBoardFiles::write_from_board(board);
    let kb = ticad_bridge::KicadBoard::open(tmp.path())
        .unwrap_or_else(|e| panic!("open temp board in KiCad bridge: {e}"));
    let kicad_report = kb
        .drc(false)
        .unwrap_or_else(|e| panic!("run KiCad DRC via bridge: {e}"));

    let ticad_viols = run_board(board, &DrcOptions::default());
    let tv: Vec<HashSet<String>> = ticad_viols
        .iter()
        .filter(|v| v.kind == kind)
        .map(|v| {
            v.items
                .iter()
                .filter_map(|i| item_uuid(board, *i))
                .collect::<HashSet<String>>()
        })
        .collect();

    let kv: Vec<HashSet<String>> = kicad_report["violations"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter(|v| v["type"].as_str() == Some(kind))
                .map(kicad_violation_items)
                .collect()
        })
        .unwrap_or_default();

    if kind == "unconnected_items" && kv.is_empty() {
        let ku = kicad_report["unconnected"].as_u64().unwrap_or(0) as usize;
        assert_eq!(
            ku,
            tv.len(),
            "KiCad vs ticad unconnected_items count mismatch: kicad={ku}, ticad={}",
            tv.len()
        );
        return;
    }

    let kitems: HashSet<String> = kv.iter().flat_map(|s| s.iter().cloned()).collect();
    let titems: HashSet<String> = tv.iter().flat_map(|s| s.iter().cloned()).collect();

    let miss = kv
        .iter()
        .filter(|s| {
            if s.is_empty() {
                tv.is_empty()
            } else {
                s.is_disjoint(&titems)
            }
        })
        .count();

    let fp = if kv.len() >= KICAD_ERROR_LIMIT {
        0
    } else {
        tv.iter()
            .filter(|s| {
                if s.is_empty() {
                    kv.is_empty()
                } else {
                    s.is_disjoint(&kitems)
                }
            })
            .count()
    };

    assert!(
        miss == 0 && fp == 0,
        "KiCad vs ticad DRC disagreement for '{kind}': kicad={}, ticad={}, missed={miss}, false_positives={fp}",
        kv.len(),
        tv.len()
    );
}
