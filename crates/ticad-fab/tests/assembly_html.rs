//! Interactive HTML assembly guide tests (REQ_OUT_091, ARCH_OUT_006).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use ticad_fab::assembly_html::AssemblyHtmlGenerator;
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_model::LayerId;

fn corpus_board(rel: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(rel);
    ticad_model::load(p).unwrap().0
}

fn generate_guide(board: ticad_model::Board, name: &str, settings: &Settings) -> (String, String) {
    let snap = Snapshot::new(Arc::new(board), name.to_string());
    let generator = AssemblyHtmlGenerator;
    generator.settings().validate(settings).unwrap();
    let mut sink = OutputSink::new();
    generator.generate(&snap, settings, &mut sink).unwrap();
    let mut files = sink.into_files();
    assert_eq!(files.len(), 1, "assembly_html must emit exactly one file");
    let file = files.pop().unwrap();
    let html = String::from_utf8(file.bytes).expect("HTML output must be valid UTF-8");
    (file.name, html)
}

fn extract_attr_values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let needle = format!("{attr}=\"");
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        if let Some(end) = after.find('"') {
            out.push(&after[..end]);
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    out
}

// req: REQ_OUT_091
#[test]
fn req_out_091_html_guide_highlights_each_bom_line_on_board() {
    let mut board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    // Ensure at least one component is on the back side so both front and back SVGs are populated.
    if let Some(fp) = board.footprints.iter_mut().find(|f| !f.reference.is_empty() && !f.reference.starts_with('#')) {
        fp.layer = LayerId::B_CU;
    }

    let reg = Registry::with_defaults();
    assert!(
        reg.get("assembly_html").is_some(),
        "assembly_html generator must be registered in Registry::with_defaults()"
    );

    let (file_name, html) = generate_guide(board, "pic_programmer", &Settings::new());
    assert_eq!(file_name, "pic_programmer-assembly.html");

    // Must contain front and back inline SVGs.
    assert!(html.contains("<svg "), "must contain inline SVG");
    assert!(html.contains("id=\"board-front\""), "must contain front board SVG");
    assert!(html.contains("id=\"board-back\""), "must contain back board SVG");
    assert!(html.contains("class=\"board-outline\""), "must draw board outline");
    assert!(html.contains("class=\"pad"), "must draw pads");
    assert!(html.contains("class=\"silk"), "must draw silkscreen");
    assert!(html.contains("class=\"comp-outline\""), "must draw component outlines");

    // Collect all element IDs present in the HTML/SVG.
    let all_ids: BTreeSet<&str> = extract_attr_values(&html, "id").into_iter().collect();

    // Every BOM row must list the SVG element IDs of its components, and every component element must exist.
    let bom_row_targets = extract_attr_values(&html, "data-targets");
    assert!(
        !bom_row_targets.is_empty(),
        "BOM table must have at least one row with data-targets"
    );

    let mut total_linked_components = 0usize;
    for targets in &bom_row_targets {
        let ids: Vec<&str> = targets.split_whitespace().collect();
        assert!(
            !ids.is_empty(),
            "every BOM row must list at least one SVG component ID"
        );
        for id in ids {
            assert!(
                all_ids.contains(id),
                "BOM row references SVG element id `{id}` which does not exist in the document"
            );
            total_linked_components += 1;
        }
    }
    assert!(total_linked_components > 0);

    // Every component SVG element must reference a valid BOM row ID.
    let comp_bom_rows = extract_attr_values(&html, "data-bom-row");
    assert!(
        !comp_bom_rows.is_empty(),
        "SVG components must reference their BOM row via data-bom-row"
    );
    for row_id in comp_bom_rows {
        assert!(
            all_ids.contains(row_id),
            "SVG component references BOM row id `{row_id}` which does not exist"
        );
    }
}

#[test]
fn file_has_no_external_references() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let (_, html) = generate_guide(board, "pic_programmer", &Settings::new());
    let lower = html.to_ascii_lowercase();

    for forbidden in [
        "http://",
        "https://",
        "<script src",
        "<link ",
        "<img ",
        "fetch(",
        "xmlhttprequest",
        "navigator.sendbeacon",
        "@import",
    ] {
        assert!(
            !lower.contains(forbidden),
            "assembly HTML must be self-contained with no external references (found `{forbidden}`)"
        );
    }
    assert!(html.contains("<style>"), "CSS must be inlined");
    assert!(html.contains("<script>"), "JS must be inlined");
}

#[test]
fn guide_is_deterministic() {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let (_, html_a) = generate_guide(board.clone(), "pic_programmer", &Settings::new());
    let (_, html_b) = generate_guide(board, "pic_programmer", &Settings::new());
    assert_eq!(html_a, html_b, "assembly guide HTML must be byte-deterministic");
}
