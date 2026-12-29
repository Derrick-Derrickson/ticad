//! `reuse.replicate_placement` (T3.081, REQ_BRD_167), `reuse.replicate_routing` (T3.082,
//! REQ_BRD_168), `reuse.copy_pattern` (T3.084, REQ_BRD_177), `reuse.append` (T3.085,
//! REQ_BRD_175) and `reuse.update` with `reuse.status` (T3.138, REQ_BRD_170) as commands: registry, tl and MCP parity, a selected reference channel, one undo
//! step and the unchanged board on a partial mapping.

use std::path::PathBuf;
use std::sync::Arc;
use ticad_dsl::generated::format_line;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::reuse::PartialMapping;
use ticad_engine::Engine;
use ticad_model::units::{mm_f64, Point};
use ticad_testkit::parity_run;

const ID: &str = "reuse.replicate_placement";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_reuse_replicate_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two instances, /A/ and /B/, of a sheet with a U and an R.
fn board(tag: &str) -> (Scratch, PathBuf) {
    let parts = [
        ("U1", "U", "A", "20 20"),
        ("R1", "R", "A", "25 20"),
        ("U11", "U", "B", "60 50"),
        ("R11", "R", "B", "80 80"),
    ];
    let mut body = String::new();
    for (i, (reference, lib, sheet, at)) in parts.iter().enumerate() {
        body += &format!(
            "(footprint \"l:{lib}\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {at})\n\
             (property \"Reference\" \"{reference}\" (at 0 -2) (layer \"F.SilkS\"))\n\
             (path \"/sheet-{sheet}/sym-{lib}\") (sheetname \"/{sheet}/\")\n\
             (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"10000000-0000-0000-0000-{i:012}\")))\n"
        );
    }
    let pcb = format!(
        "(kicad_pcb (version 20241229) (generator \"ticad\")\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (37 \"F.SilkS\" user))\n(net 0 \"\")\n{body})\n"
    );
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, pcb).expect("write board");
    (dir, path)
}

fn position(e: &Engine, reference: &str) -> Point {
    e.board().expect("board").footprint(reference).expect("footprint").pos
}

// req: REQ_BRD_167
#[test]
fn req_brd_167_replicate_placement_command_parity_and_one_undo_step() {
    let (_dir, path) = board("parity");
    let params = Params::new().text("source", "/A/").text("anchor", "U1");
    let outcome = parity_run(&registry, &path, &[], ID, params.clone(), |reg, p| {
        format_line(reg, ID, p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    // The selected components as the reference channel, the target named by its sheet.
    let selected = Params::new().text("source", "selection").text("anchor", "U1").text("targets", "/B/");
    let by_selection = parity_run(&registry, &path, &["select.set U1 R1"], ID, selected.clone(), |reg, p| {
        format_line(reg, ID, p).expect("format_line")
    });
    assert_eq!(by_selection.steps, 1);
    assert!(by_selection.bytes == outcome.bytes, "a sheet and its selected components give one board");

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let before = e.s().expect("session").to_kicad_string();
    let nothing = e.invoke(ID, selected);
    assert!(nothing.is_error && nothing.text.contains("selected"), "{}", nothing.text);
    let done = e.invoke(ID, params);
    assert!(!done.is_error, "{}", done.text);
    assert_eq!(position(&e, "R11"), Point::new(mm_f64(65.0), mm_f64(50.0)));
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}

// req: REQ_BRD_167
#[test]
fn req_brd_167_replicate_placement_command_returns_partial_mapping() {
    let (_dir, path) = board("partial");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let before = e.s().expect("session").to_kicad_string();
    let history = e.s().expect("session").history().len();
    // The target list has no resistor, so R1 stays unmatched.
    let params = Params::new().text("source", "/A/").text("anchor", "U1").text("targets", "U11");
    let reply = e.invoke(ID, params);
    assert!(!reply.is_error, "{}", reply.text);
    let sets = PartialMapping::from_reply(&reply.text);
    assert_eq!(sets.len(), 1, "{}", reply.text);
    assert_eq!(sets[0].source, ["R1", "U1"]);
    assert_eq!(sets[0].map, "U1:U11");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
    assert_eq!(e.s().expect("session").history().len(), history);
}

/// The two channels placed alike, with a track on the reference channel's internal net.
fn routed_board(tag: &str) -> (Scratch, PathBuf) {
    let parts = [
        ("U1", "U", "A", "20 20", 1),
        ("R1", "R", "A", "25 20", 1),
        ("U11", "U", "B", "60 50", 2),
        ("R11", "R", "B", "65 50", 2),
    ];
    let mut body = String::new();
    for (i, (reference, lib, sheet, at, net)) in parts.iter().enumerate() {
        body += &format!(
            "(footprint \"l:{lib}\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {at})\n\
             (property \"Reference\" \"{reference}\" (at 0 -2) (layer \"F.SilkS\"))\n\
             (path \"/sheet-{sheet}/sym-{lib}\") (sheetname \"/{sheet}/\")\n\
             (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"N{net}\") (uuid \"10000000-0000-0000-0000-{i:012}\")))\n"
        );
    }
    let pcb = format!(
        "(kicad_pcb (version 20241229) (generator \"ticad\")\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (37 \"F.SilkS\" user))\n(net 0 \"\")\n\
         (net 1 \"N1\")\n(net 2 \"N2\")\n{body}\
         (segment (start 20 20) (end 25 20) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"20000000-0000-0000-0000-000000000000\")))\n"
    );
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, pcb).expect("write board");
    (dir, path)
}

// req: REQ_BRD_168
#[test]
fn req_brd_168_replicate_routing_command_parity_and_one_undo_step() {
    const ROUTING: &str = "reuse.replicate_routing";
    let (_dir, path) = routed_board("routing");
    let params = Params::new().text("source", "/A/").text("anchor", "U1");
    let outcome = parity_run(&registry, &path, &[], ROUTING, params.clone(), |reg, p| {
        format_line(reg, ROUTING, p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let selected = Params::new().text("source", "selection").text("anchor", "U1").text("targets", "/B/");
    let by_selection = parity_run(&registry, &path, &["select.set U1 R1"], ROUTING, selected, |reg, p| {
        format_line(reg, ROUTING, p).expect("format_line")
    });
    assert!(by_selection.bytes == outcome.bytes, "a sheet and its selected components give one board");

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let before = e.s().expect("session").to_kicad_string();
    let done = e.invoke(ROUTING, params);
    assert!(!done.is_error, "{}", done.text);
    let b = e.board().expect("board");
    let net = b.net("N2").expect("net");
    let copied: Vec<_> = b.tracks.iter().filter(|t| t.net == net).map(|t| t.endpoints()).collect();
    let at = |x, y| Point::new(mm_f64(x), mm_f64(y));
    assert_eq!(copied, [(at(60.0, 50.0), at(65.0, 50.0))]);
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}

// req: REQ_BRD_170
#[test]
fn req_brd_170_update_command_parity_and_one_undo_step() {
    const UPDATE: &str = "reuse.update";
    let (_dir, path) = board("update");
    let setup = ["reuse.replicate_placement /A/ U1", "edit.move 27,23 items=R1"];
    let params = Params::new().text("source", "/A/");
    let outcome = parity_run(&registry, &path, &setup, UPDATE, params.clone(), |reg, p| {
        format_line(reg, UPDATE, p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    for (id, params) in [
        ("reuse.replicate_placement", Params::new().text("source", "/A/").text("anchor", "U1")),
        ("edit.move", Params::new().text("target", "27,23").text("items", "R1")),
    ] {
        let done = e.invoke(id, params);
        assert!(!done.is_error, "{id}: {}", done.text);
    }
    let status = e.invoke("reuse.status", Params::new());
    assert!(status.text.contains("1 of 1") && status.text.contains("/A/ at U11"), "{}", status.text);
    let before = e.s().expect("session").to_kicad_string();
    let done = e.invoke(UPDATE, params);
    assert!(!done.is_error, "{}", done.text);
    assert_eq!(position(&e, "R11"), Point::new(mm_f64(67.0), mm_f64(53.0)), "{}", done.text);
    let status = e.invoke("reuse.status", Params::new());
    assert!(status.text.contains("up to date"), "{}", status.text);
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}

// req: REQ_BRD_177
#[test]
fn req_brd_177_copy_pattern_command_parity_and_one_undo_step() {
    const PATTERN: &str = "reuse.copy_pattern";
    let (_dir, path) = board("pattern");
    let params = Params::new().text("source", "U1,R1").text("target", "R11,U11").text("anchor", "U1");
    let outcome = parity_run(&registry, &path, &[], PATTERN, params.clone(), |reg, p| {
        format_line(reg, PATTERN, p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let before = e.s().expect("session").to_kicad_string();
    let done = e.invoke(PATTERN, params);
    assert!(!done.is_error, "{}", done.text);
    assert_eq!(position(&e, "R11"), Point::new(mm_f64(65.0), mm_f64(50.0)));
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_append_board_command_parity_and_one_undo_step() {
    const APPEND: &str = "reuse.append";
    let (dir, path) = board("append");
    let (_other, routed) = routed_board("append_source");
    let source = dir.0.join("module.kicad_pcb");
    std::fs::copy(&routed, &source).expect("copy the source board");
    let source = source.display().to_string();
    let params = Params::new().text("file", &source).text("at", "120,80").text("nets", "map:N1=A,*=prefix:M_");
    let outcome = parity_run(&registry, &path, &[], APPEND, params.clone(), |reg, p| {
        format_line(reg, APPEND, p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let before = e.s().expect("session").to_kicad_string();
    let done = e.invoke(APPEND, params);
    assert!(!done.is_error && done.text.contains("group 'module'"), "{}", done.text);
    let b = e.board().expect("board");
    assert_eq!(b.footprints.len(), 8);
    assert!(b.net("A").is_some() && b.net("M_N2").is_some(), "{:?}", b.nets);
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);

    let refused = e.invoke(APPEND, Params::new().text("file", &source).text("nets", "both"));
    assert!(refused.is_error && refused.text.contains("nets:"), "{}", refused.text);
    let missing = e.invoke(APPEND, Params::new().text("file", "no_such_board.kicad_pcb"));
    assert!(missing.is_error, "{}", missing.text);
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}

// req: REQ_BRD_176
#[test]
fn req_brd_176_paste_command_takes_the_net_options_and_reports() {
    let (dir, path) = board("paste_nets");
    let text = "(kicad_pcb (version 20260206) (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal)) \
        (segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net \"CLK\") (uuid \"00000000-0000-4000-8000-000000000001\")) \
        (segment (start 0 1) (end 10 1) (width 0.25) (layer \"In1.Cu\") (net \"CLK\") (uuid \"00000000-0000-4000-8000-000000000002\")))";
    let params = Params::new().text("text", text).text("nets", "prefix:X_");
    let outcome = parity_run(&registry, &path, &[], "edit.paste", params.clone(), |reg, p| {
        format_line(reg, "edit.paste", p).expect("format_line")
    });
    assert_eq!(outcome.steps, 1);

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&path).expect("open");
    let done = e.invoke("edit.paste", params);
    assert!(!done.is_error && done.text.contains("In1.Cu: 1"), "{}", done.text);
    assert!(e.board().expect("board").net("X_CLK").is_some());
    drop(dir);
}
