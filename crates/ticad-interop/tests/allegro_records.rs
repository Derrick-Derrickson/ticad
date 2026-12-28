//! Tests of the Allegro board reader (T4.083).

use std::collections::BTreeMap;
use std::path::PathBuf;

use ticad_interop::import::allegro::{
    read_board, AllegroBoard, AllegroError, Point, Segment, SourceFormat, Symbol, Version,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/allegro").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// KiCad's per-type block counts for a board, from its `object_types` table of `0xNN_NAME` keys.
fn reference_counts(name: &str) -> BTreeMap<u8, usize> {
    let json: serde_json::Value = serde_json::from_slice(&fixture(name)).expect("reference json");
    json["object_types"]
        .as_object()
        .expect("object_types")
        .iter()
        .map(|(k, v)| {
            let kind = u8::from_str_radix(&k[2..4], 16).expect("block type");
            (kind, v.as_u64().expect("count") as usize)
        })
        .collect()
}

fn mil(x: f64, y: f64) -> Point {
    Point { x: x * 0.0254, y: y * 0.0254 }
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9
}

fn check_binary(board: &str, reference: &str, version: Version) -> AllegroBoard {
    let b = read_board(&fixture(board)).unwrap_or_else(|e| panic!("{board}: {e}"));
    assert!(matches!(b.format, SourceFormat::Binary { version: v, .. } if v == version), "{board}");
    let expected = reference_counts(reference);
    assert_eq!(b.block_counts, expected, "{board}: blocks of each type");

    // Every record of each kind comes out as a typed record.
    let count = |kind: u8| expected.get(&kind).copied().unwrap_or(0);
    assert_eq!(b.nets.len(), count(0x1B), "{board} nets");
    assert_eq!(b.clines.len(), count(0x05), "{board} clines");
    assert_eq!(b.vias.len(), count(0x33), "{board} vias");
    assert_eq!(b.padstacks.len(), count(0x1C), "{board} padstacks");
    assert_eq!(b.symbol_definitions.len(), count(0x2B), "{board} symbol definitions");
    assert_eq!(b.symbols.len(), count(0x2D), "{board} symbols");
    assert_eq!(b.constraint_sets.len(), count(0x1D), "{board} constraint sets");
    let texts = b.texts.len()
        + b.symbols.iter().map(|s| s.texts.len()).sum::<usize>()
        + b.symbol_definitions.iter().map(|d| d.texts.len()).sum::<usize>();
    assert_eq!(texts, count(0x30), "{board} texts");

    let stack: Vec<&str> = b.stack.iter().map(|l| &*l.name).collect();
    assert_eq!(stack, ["TOP", "BOTTOM"], "{board}");
    assert_eq!(&*b.constraint_sets[0].name, "DEFAULT", "{board}");
    assert_eq!(b.constraint_sets[0].layers.len(), 2, "{board}");
    assert!(b.constraint_sets[0].layers[0].line_width > 0.0, "{board}");
    assert!(!b.shapes.is_empty(), "{board}");
    assert!(b.clines.iter().all(|c| &*c.layer.class == "ETCH" && !c.segments.is_empty()), "{board}");
    assert!(b.symbols.iter().flat_map(|s| &s.pins).all(|p| p.padstack.is_some()), "{board}");
    assert!(b.symbols.iter().any(|s| !s.refdes.is_empty() && !s.pins.is_empty()), "{board}");
    assert!(b.nets.iter().any(|n| !n.name.is_empty()), "{board}");
    b
}

/// A point of a symbol on the board: mirrored in X, then turned, then moved.
fn placed(s: &Symbol, p: Point) -> Point {
    let x = if s.mirrored { -p.x } else { p.x };
    let (sin, cos) = s.rotation.to_radians().sin_cos();
    Point { x: s.at.x + x * cos - p.y * sin, y: s.at.y + x * sin + p.y * cos }
}

fn ends(s: &Segment) -> [Point; 2] {
    match *s {
        Segment::Line { start, end, .. } | Segment::Arc { start, end, .. } => [start, end],
    }
}

/// Coordinates, placement and net references agree with each other: clines start and stop on
/// pins of their own net. Text that belongs to a symbol or a definition is not board text.
fn check_positions(b: &AllegroBoard) {
    let mut routed = 0;
    for s in &b.symbols {
        for pin in &s.pins {
            let at = placed(s, pin.at);
            let ends_here = b.clines.iter().flat_map(|c| {
                c.segments.iter().flat_map(ends).filter(move |&e| close(e, at)).map(move |_| c.net)
            });
            for net in ends_here {
                assert_eq!(net, pin.net, "{} pin {}", s.refdes, pin.number);
                routed += 1;
            }
        }
    }
    assert!(routed >= 8, "only {routed} cline ends on pins");
    assert!(b.texts.iter().all(|t| !t.value.contains('*')), "definition text on the board");
    assert!(b.texts.iter().all(|t| &*t.layer.subclass != "PIN_NUMBER"), "pin text on the board");
    assert!(b.symbol_definitions.iter().any(|d| d.texts.iter().any(|t| t.value.contains('*'))));
}

/// Figures that follow from the parts: a 20 mm square board and a 2.54 mm pin header.
fn check_led(b: &AllegroBoard) {
    let mm = |x, y| Point { x, y };
    let outline = b.shapes.iter().find(|s| &*s.layer.subclass == "OUTLINE").unwrap();
    for corner in [mm(0.0, 0.0), mm(20.0, 0.0), mm(20.0, 20.0), mm(0.0, 20.0)] {
        assert!(outline.outline.iter().any(|s| close(ends(s)[0], corner)), "{corner:?}");
    }
    let net = |i: Option<usize>| i.map(|i| &*b.nets[i].name);
    assert_eq!(b.vias.len(), 1);
    assert!(close(b.vias[0].at, mm(7.9, 5.8)));
    assert_eq!(net(b.vias[0].net), Some("GND"));
    let j1 = b.symbols.iter().find(|s| &*s.refdes == "J1").unwrap();
    assert!(close(j1.at, mm(12.0, 11.5)) && !j1.pins_on_board);
    assert!(close(placed(j1, j1.pins[1].at), mm(12.0, 8.96)));
    assert_eq!(net(j1.pins[1].net), Some("GND"));
    let d2 = b.symbols.iter().find(|s| &*s.refdes == "D2").unwrap();
    assert!(d2.mirrored && d2.rotation == 270.0);
    assert!(close(placed(d2, d2.pins[0].at), mm(16.5, 6.8)));
    assert!(d2.texts.iter().any(|t| &*t.layer.subclass == "PIN_NUMBER" && &*t.value == "1"));
}

#[test]
fn allegro_reader_decodes_sample_boards() {
    let trs80 = check_binary("TRS80_POWER.brd", "TRS80_POWER_allegro.json", Version::V166);
    let led = check_binary("led_youtube.brd", "led_youtube_allegro.json", Version::V174);
    check_positions(&trs80);
    check_positions(&led);
    check_led(&led);

    // The extract form. The figures are counted from the rows of the file.
    let b = read_board(&fixture("All_Preamp.brd.alg")).unwrap();
    assert_eq!(b.format, SourceFormat::AsciiExtract);
    assert_eq!(b.stack.len(), 5);
    assert_eq!(b.padstacks.len(), 10);
    assert_eq!(b.symbol_definitions.len(), 8);
    assert_eq!(b.symbols.len(), 34);
    assert_eq!(b.symbols.iter().map(|s| s.pins.len()).sum::<usize>(), 66);
    assert_eq!(b.nets.len(), 19);
    assert_eq!(b.clines.len(), 57);
    assert_eq!(b.vias.len(), 8);
    assert_eq!(b.shapes.len(), 10);
    assert_eq!(b.graphics.len(), 18);
    assert_eq!(b.texts.len(), 32);
    assert_eq!(b.symbols.iter().map(|s| s.texts.len()).sum::<usize>(), 167);

    let net = |name: &str| b.nets.iter().position(|n| &*n.name == name).unwrap();
    assert_eq!(b.nets[net("VCC")].min_line_width, Some(24.0 * 0.0254));
    let cline = &b.clines[0];
    assert_eq!((cline.net, &*cline.layer.subclass), (Some(net("VCC")), "TOP"));
    let Segment::Line { start, end, width } = cline.segments[0] else { panic!("line expected") };
    assert!(close(start, mil(881.0, 540.0)) && close(end, mil(659.0, 540.0)));
    assert!((width - 24.0 * 0.0254).abs() < 1e-9);

    let via = &b.vias[0];
    assert!(close(via.at, mil(1180.0, 220.0)));
    assert_eq!(via.net, Some(net("N13381")));
    let pad = &b.padstacks[via.padstack.unwrap()];
    assert_eq!((&*pad.name, pad.plated), ("VIA", Some(true)));
    assert!((pad.drill - 16.0 * 0.0254).abs() < 1e-9);
    let top = pad.layers.iter().find(|l| &*l.layer == "TOP").unwrap();
    assert!((top.pad.as_ref().unwrap().width - 24.0 * 0.0254).abs() < 1e-9);

    let outline = b.shapes.iter().find(|s| &*s.layer.subclass == "DESIGN_OUTLINE").unwrap();
    assert_eq!(outline.outline.len(), 4);
    let r2 = b.symbols.iter().find(|s| &*s.refdes == "R2").unwrap();
    assert!(r2.pins_on_board);
    assert_eq!(r2.pins.iter().find(|p| &*p.number == "1").unwrap().net, Some(net("VCC")));
}

fn message(data: &[u8]) -> String {
    read_board(data).expect_err("must not read").to_string()
}

#[test]
fn allegro_reader_reports_unsupported_version_clearly() {
    // Allegro before 16.0: the message names the release that wrote the file.
    let mut old = vec![0u8; 0x200];
    old[..4].copy_from_slice(&0x0010_0003u32.to_le_bytes());
    old[0xF8..0x102].copy_from_slice(b"Allegro 13");
    assert!(matches!(read_board(&old), Err(AllegroError::UnsupportedVersion { older: true, .. })));
    let m = message(&old);
    assert!(m.contains("Allegro 13") && m.contains("before 16.0"), "{m}");
    assert!(m.contains("ASCII extract") && m.contains("extracta"), "{m}");

    // A version newer than the known layouts, on an otherwise good board: the version is what
    // is reported, not a parse error further on.
    let mut newer = fixture("led_youtube.brd");
    newer[..4].copy_from_slice(&0x0017_0000u32.to_le_bytes());
    let m = message(&newer);
    assert!(m.contains("0x00170000") && m.contains("ASCII extract"), "{m}");
    assert!(!m.contains("before 16.0"), "{m}");

    // An extract with no view of a board is not an empty board.
    let m = message(b"A!REFDES!COMP_VALUE!\nS!R1!10k!\n");
    assert!(m.contains("no view of a board"), "{m}");

    assert_eq!(read_board(b"(kicad_pcb (version 1))"), Err(AllegroError::NotAllegro));
    assert_eq!(read_board(b""), Err(AllegroError::NotAllegro));

    // Over the size limit, either form is too large rather than corrupt. Only the pages
    // written here are touched.
    let mut large = vec![0u8; (1 << 30) + 1];
    for head in [&b"A!"[..], &0x0014_0900u32.to_le_bytes()] {
        large[..head.len()].copy_from_slice(head);
        assert_eq!(read_board(&large), Err(AllegroError::TooLarge { bytes: large.len() }));
    }
    let m = message(&large);
    assert!(m.contains("too large") && m.contains("1 GiB"), "{m}");
    assert!(!m.contains("corrupt"), "{m}");
}

#[test]
fn allegro_reader_never_panics_on_truncated_file() {
    for name in ["TRS80_POWER.brd", "led_youtube.brd"] {
        let data = fixture(name);
        // The header byte by byte, then steps that do not align with the blocks.
        let lengths = (0..0x300).chain((0x300..data.len()).step_by(211));
        let mut late = Vec::new();
        for len in lengths {
            if read_board(&data[..len]).is_ok() {
                late.push(len);
            }
        }
        // Only a cut among the last blocks, which are on no list, can go unnoticed.
        assert!(late.iter().all(|&l| l > data.len() / 10 * 9), "{name} read whole when cut at {late:?}");
        // Damaged counts, keys and lengths must not panic, loop or exhaust memory either.
        for at in (4..data.len() - 4).step_by(401) {
            for word in [u32::MAX, 0x7FFF, 0] {
                let mut bad = data.clone();
                bad[at..at + 4].copy_from_slice(&word.to_le_bytes());
                let _ = read_board(&bad);
            }
        }
    }
    let data = fixture("All_Preamp.brd.alg");
    for len in (0..2000).chain((2000..data.len()).step_by(211)) {
        let _ = read_board(&data[..len]);
    }
}
