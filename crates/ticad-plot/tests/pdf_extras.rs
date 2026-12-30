//! T4.122: PDF bookmarks, document metadata and component pop-ups (ARCH_OUT_005).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

use ticad_fab::framework::{run_outputs, OutputDef, OutputFile, Registry, Settings, Snapshot};
use ticad_model::{Board, Footprint, Nm, Point};

/// PDF points per board millimetre.
const PT_PER_MM: f64 = 72.0 / 25.4;

/// R1 and R10 are on the front, R2 on the back. The value of R2 needs escaping.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (35 "F.Fab" user) (33 "B.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (title_block (title "Extras test") (rev "B") (date "2026-01-02") (company "Acme"))
  (gr_rect (start 20 20) (end 120 80) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "lib:R_0603" (layer "F.Cu") (uuid "fp-10") (at 90 60)
    (property "Reference" "R10" (at 0 -3 0) (layer "F.Fab") (uuid "r10-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "4k7" (at 0 3 0) (layer "F.Fab") (uuid "r10-value") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "a1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "a2")))
  (footprint "lib:R_0805" (layer "B.Cu") (uuid "fp-2") (at 60 40)
    (property "Reference" "R2" (at 0 -3 0) (layer "B.Fab") (uuid "r2-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "1\\2) (x <y> /JS Ω" (at 0 3 0) (layer "B.Fab") (uuid "r2-value") (effects (font (size 1 1) (thickness 0.15))))
    (property "MPN" "RC0805)>>" (at 0 0 0) (layer "B.Fab") (hide yes) (uuid "r2-mpn") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "B.Cu" "B.Mask") (uuid "b1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "B.Cu" "B.Mask") (uuid "b2")))
  (footprint "lib:R_0402" (layer "F.Cu") (uuid "fp-1") (at 30 30)
    (property "Reference" "R1" (at 0 -3 0) (layer "F.Fab") (uuid "r1-ref") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "10k" (at 0 3 0) (layer "F.Fab") (uuid "r1-value") (effects (font (size 1 1) (thickness 0.15))))
    (property "MPN" "ABC-123" (at 0 0 0) (layer "F.Fab") (hide yes) (uuid "r1-mpn") (effects (font (size 1 1) (thickness 0.15))))
    (property "Supplier" "Any" (at 0 0 0) (layer "F.Fab") (hide yes) (uuid "r1-sup") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "c1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "c2"))))
"#;

fn board(test: &str) -> Board {
    let dir = std::env::temp_dir().join(format!("ticad-pdf-extras-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let loaded = ticad_model::load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    loaded.unwrap().0
}

/// The corpus board, read only. None only when the corpus is switched off.
fn corpus(dir: &str, file: &str) -> Option<Snapshot> {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return None;
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(dir).join(format!("{file}.kicad_pcb"));
    Some(Snapshot::new(Arc::new(ticad_model::load(path).unwrap().0), file))
}

/// Run the `plot` output generator in PDF, with `extra` settings.
fn plot(snapshot: &Snapshot, layers: &[&str], extra: &[(&str, toml::Value)]) -> Vec<OutputFile> {
    let mut settings = Settings::new();
    settings.set("format", toml::Value::String("pdf".into()));
    settings.set("layers", toml::Value::Array(layers.iter().map(|&l| l.into()).collect()));
    for (key, value) in extra {
        settings.set(*key, value.clone());
    }
    let mut registry = Registry::new();
    ticad_plot::register(&mut registry).unwrap();
    let defs = [OutputDef { generator: "plot".into(), settings, name: None }];
    run_outputs(snapshot, &registry, &defs, None).unwrap()
}

const MULTI: (&str, toml::Value) = ("multi_page", toml::Value::Boolean(true));
const POPUPS: (&str, toml::Value) = ("popups", toml::Value::Boolean(true));

fn text_setting(key: &'static str, value: &str) -> (&'static str, toml::Value) {
    (key, toml::Value::String(value.into()))
}

// ---- Reading the file back. ----

/// The objects of a file by number: the dictionary of each, read by the cross-reference table.
struct File {
    objects: BTreeMap<usize, String>,
    trailer: String,
}

fn read(bytes: &[u8]) -> File {
    // An independent interpreter reads it too.
    Pdf::new(bytes.to_vec()).unwrap_or_else(|e| panic!("hayro cannot read the file: {e:?}"));
    let tail = std::str::from_utf8(&bytes[bytes.len() - 40..]).unwrap();
    let at: usize = tail.split("startxref\n").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
    let mut lines = std::str::from_utf8(&bytes[at..]).unwrap().lines();
    assert_eq!(lines.next(), Some("xref"));
    let size: usize = lines.next().unwrap().strip_prefix("0 ").unwrap().parse().unwrap();
    lines.next();
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let mut objects = BTreeMap::new();
    for number in 1..size {
        let offset: usize = lines.next().unwrap()[..10].parse().unwrap();
        let head = format!("{number} 0 obj\n");
        assert!(bytes[offset..].starts_with(head.as_bytes()), "offset of object {number}");
        let body = &bytes[offset + head.len()..];
        let end = find(body, b"\nendobj").unwrap();
        let end = find(&body[..end], b">>\nstream\n").map_or(end, |dict| dict + 2);
        objects.insert(number, String::from_utf8(body[..end].to_vec()).unwrap());
    }
    assert_eq!(lines.next(), Some("trailer"));
    File { objects, trailer: lines.next().unwrap().to_owned() }
}

/// What follows `/key ` in `dict`.
fn after<'a>(dict: &'a str, key: &str) -> Option<&'a str> {
    dict.split_once(&format!("/{key} ")).map(|(_, rest)| rest)
}

/// The object `/key N 0 R` refers to.
fn reference(dict: &str, key: &str) -> Option<usize> {
    after(dict, key)?.split_whitespace().next()?.parse().ok()
}

/// The words of the array `/key [..]`.
fn array<'a>(dict: &'a str, key: &str) -> Option<Vec<&'a str>> {
    let rest = after(dict, key)?.strip_prefix('[')?;
    Some(rest.split_once(']')?.0.split_whitespace().collect())
}

/// The text string `/key (..)` or `/key <FEFF..>`.
fn string(dict: &str, key: &str) -> Option<String> {
    let rest = after(dict, key)?;
    if let Some(hex) = rest.strip_prefix("<FEFF") {
        let hex = hex.split_once('>').unwrap().0;
        let units: Vec<u16> = (0..hex.len()).step_by(4).map(|i| u16::from_str_radix(&hex[i..i + 4], 16).unwrap()).collect();
        return Some(String::from_utf16(&units).unwrap());
    }
    let mut chars = rest.strip_prefix('(')?.chars();
    let mut out = String::new();
    loop {
        match chars.next().expect("an unterminated string") {
            ')' => return Some(out),
            '(' => panic!("an unescaped parenthesis in {dict}"),
            '\\' => out.push(chars.next().unwrap()),
            c => out.push(c),
        }
    }
}

impl File {
    fn catalog(&self) -> &str {
        &self.objects[&reference(&self.trailer, "Root").unwrap()]
    }

    fn info(&self) -> &str {
        &self.objects[&reference(&self.trailer, "Info").unwrap()]
    }

    /// The page objects in order.
    fn pages(&self) -> Vec<usize> {
        let tree = &self.objects[&reference(self.catalog(), "Pages").unwrap()];
        array(tree, "Kids").unwrap().chunks(3).map(|r| r[0].parse().unwrap()).collect()
    }

    /// The bookmarks below `parent`, in order, checking the links between them.
    fn children(&self, parent: usize) -> Vec<(usize, &str)> {
        let dict = &self.objects[&parent];
        let mut out: Vec<(usize, &str)> = Vec::new();
        let mut next = reference(dict, "First");
        while let Some(n) = next {
            let item = self.objects[&n].as_str();
            assert_eq!(reference(item, "Parent"), Some(parent), "{item}");
            assert_eq!(reference(item, "Prev"), out.last().map(|o| o.0), "{item}");
            out.push((n, item));
            next = reference(item, "Next");
        }
        assert_eq!(reference(dict, "Last"), out.last().map(|o| o.0));
        out
    }

    /// The bookmark groups by title, with their entries.
    fn bookmarks(&self) -> BTreeMap<String, Vec<Bookmark>> {
        let root = reference(self.catalog(), "Outlines").expect("an outline");
        let pages = self.pages();
        let mut out = BTreeMap::new();
        for (group, dict) in self.children(root) {
            let entries = self
                .children(group)
                .into_iter()
                .map(|(_, item)| {
                    let dest = array(item, "Dest").unwrap_or_else(|| panic!("a destination in {item}"));
                    let page: usize = dest[0].parse().unwrap();
                    Bookmark {
                        title: string(item, "Title").unwrap(),
                        page: pages.iter().position(|&p| p == page).expect("the destination is a page"),
                        view: dest[3..].iter().map(|w| w.to_string()).collect(),
                    }
                })
                .collect();
            out.insert(string(dict, "Title").unwrap(), entries);
        }
        out
    }

    /// The annotations of each page.
    fn annotations(&self) -> Vec<Vec<&str>> {
        self.pages()
            .iter()
            .map(|p| {
                let Some(refs) = array(&self.objects[p], "Annots") else { return Vec::new() };
                refs.chunks(3).map(|r| self.objects[&r[0].parse::<usize>().unwrap()].as_str()).collect()
            })
            .collect()
    }

    /// The top left corner of a page on the board, when the page is sized by the board.
    fn board_point(&self, page: usize, origin: Point, x: f64, y: f64) -> Point {
        let dict = &self.objects[&self.pages()[page]];
        let height: f64 = array(dict, "MediaBox").unwrap()[3].parse().unwrap();
        let nm = |pt: f64| (pt / PT_PER_MM * 1e6).round() as Nm;
        Point::new(origin.x + nm(x), origin.y + nm(height - y))
    }
}

struct Bookmark {
    title: String,
    page: usize,
    /// The destination after the page: its kind and numbers.
    view: Vec<String>,
}

/// The corners, on the board, of a `[left bottom right top]` rectangle of `page`.
fn board_rect(file: &File, page: usize, origin: Point, numbers: &[impl AsRef<str>]) -> (Point, Point) {
    let n: Vec<f64> = numbers.iter().map(|w| w.as_ref().parse().unwrap()).collect();
    assert!(n[0] < n[2] && n[1] < n[3], "{n:?}");
    (file.board_point(page, origin, n[0], n[3]), file.board_point(page, origin, n[2], n[1]))
}

fn holds((min, max): (Point, Point), p: Point) -> bool {
    p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y
}

/// The top left corner of a page sized by the board's extents.
fn board_origin(board: &Board) -> Point {
    let min = board.bbox().inflate(ticad_plot::pdf::BOARD_MARGIN).min;
    Point::new(min.x, min.y)
}

fn footprint<'a>(board: &'a Board, reference: &str) -> &'a Footprint {
    board.footprint(reference).unwrap()
}

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as Nm, (y * 1e6).round() as Nm)
}

// req: REQ_OUT_046
#[test]
fn req_out_046_pdf_bookmarks_for_pages_layers_components() {
    let snapshot = Snapshot::new(Arc::new(board("bookmarks")), "b");
    let layers = ["F.Cu", "B.Cu", "F.Fab", "B.Fab", "Edge.Cuts"];
    let files = plot(&snapshot, &layers, &[MULTI, text_setting("page", "board")]);
    let file = read(&files[0].bytes);
    assert!(file.catalog().contains("/PageMode /UseOutlines"), "{}", file.catalog());
    let groups = file.bookmarks();
    assert_eq!(groups.keys().collect::<Vec<_>>(), ["Components", "Layers", "Pages"]);

    let pages = &groups["Pages"];
    assert_eq!(pages.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Page 1", "Page 2", "Page 3", "Page 4", "Page 5"]);
    assert!(pages.iter().enumerate().all(|(i, b)| b.page == i && b.view == ["/Fit"]));
    let listed = &groups["Layers"];
    assert_eq!(listed.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), layers);
    assert!(listed.iter().enumerate().all(|(i, b)| b.page == i));

    // Components in the natural order of their references, each on the assembly page of its side
    // and at its location.
    let components = &groups["Components"];
    assert_eq!(components.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["R1 (10k)", "R2 (1\\2) (x <y> /JS Ω)", "R10 (4k7)"]);
    let origin = board_origin(&snapshot.board);
    for (entry, (reference, page)) in components.iter().zip([("R1", 2), ("R2", 3), ("R10", 2)]) {
        assert_eq!(entry.page, page, "{reference}");
        assert_eq!(entry.view[0], "/FitR");
        let view = board_rect(&file, entry.page, origin, &entry.view[1..]);
        let f = footprint(&snapshot.board, reference);
        assert!(f.pads.iter().all(|p| holds(view, p.pos)), "{reference}: {view:?}");
        // The view is about the component, not the whole board.
        assert!(view.1.x - view.0.x < 20_000_000 && view.1.y - view.0.y < 20_000_000, "{reference}: {view:?}");
    }

    // Each single-layer file has its own page, layer and component entries.
    let single = plot(&snapshot, &layers, &[]);
    assert_eq!(single.len(), 5);
    for (file, layer) in single.iter().zip(layers) {
        let groups = read(&file.bytes).bookmarks();
        assert_eq!(groups["Pages"].len(), 1, "{layer}");
        assert_eq!(groups["Layers"][0].title, layer);
        assert_eq!(groups["Components"].len(), 3, "{layer}");
    }

    // A scaled and mirrored plot: the bookmark follows the component.
    let extra = [MULTI, text_setting("page", "board"), text_setting("mirror", "mirrored"), ("scale", toml::Value::Float(2.0))];
    let turned = plot(&snapshot, &["F.Fab", "Edge.Cuts"], &extra);
    let turned = read(&turned[0].bytes);
    let entry = &turned.bookmarks()["Components"][0];
    let bbox = snapshot.board.bbox();
    let centre = Point::new((bbox.min.x + bbox.max.x) / 2, (bbox.min.y + bbox.max.y) / 2);
    let moved = |p: Point| Point::new(centre.x - 2 * (p.x - centre.x), centre.y + 2 * (p.y - centre.y));
    // The page is sized by the scaled board.
    let grown = Point::new(centre.x + 2 * (bbox.min.x - centre.x) - ticad_plot::pdf::BOARD_MARGIN, centre.y + 2 * (bbox.min.y - centre.y) - ticad_plot::pdf::BOARD_MARGIN);
    let view = board_rect(&turned, entry.page, grown, &entry.view[1..]);
    let r1 = footprint(&snapshot.board, "R1");
    assert!(r1.pads.iter().all(|p| holds(view, moved(p.pos))), "{view:?}");
    assert!(!holds(view, mm(30.0, 30.0)), "{view:?}");
}

// req: REQ_OUT_046
#[test]
fn req_out_046_pdf_bookmarks_every_component_of_a_corpus_board() {
    let Some(snapshot) = corpus("video", "video") else { return };
    let files = plot(&snapshot, &["F.Fab", "B.Cu"], &[MULTI, text_setting("page", "board")]);
    let file = read(&files[0].bytes);
    let components = &file.bookmarks()["Components"];
    let board = &*snapshot.board;
    assert_eq!(components.len(), board.footprints.len());
    let origin = board_origin(board);
    let mut unmatched: Vec<&Footprint> = board.footprints.iter().collect();
    for entry in components {
        let view = board_rect(&file, entry.page, origin, &entry.view[1..]);
        let at = unmatched
            .iter()
            .position(|f| entry.title.starts_with(&f.reference) && f.pads.iter().all(|p| holds(view, p.pos)))
            .unwrap_or_else(|| panic!("no component for `{}` at {view:?}", entry.title));
        unmatched.swap_remove(at);
    }
}

// req: REQ_OUT_047
#[test]
fn req_out_047_pdf_document_metadata() {
    let mut b = board("metadata");
    let snapshot = Snapshot::new(Arc::new(b.clone()), "b");

    // What the board says of itself; no date unless the job gives one.
    let files = plot(&snapshot, &["F.Cu"], &[]);
    let file = read(&files[0].bytes);
    let info = file.info();
    assert_eq!(string(info, "Title").as_deref(), Some("Extras test"), "{info}");
    assert_eq!(string(info, "Author").as_deref(), Some("Acme"), "{info}");
    assert_eq!(string(info, "Creator").as_deref(), Some("ticad"), "{info}");
    assert_eq!(string(info, "Producer").as_deref(), Some("ticad"), "{info}");
    for key in ["Subject", "Keywords", "CreationDate", "ModDate"] {
        assert_eq!(after(info, key), None, "{key} in {info}");
    }

    // Project variables of the names, and the file name for a board without a title.
    for (name, value) in [("AUTHOR", "A. Person"), ("SUBJECT", "Power (rev ${REVISION})"), ("KEYWORDS", "psu, 5 V")] {
        b.vars.user.insert(name.into(), value.into());
    }
    b.vars.title.clear();
    let snapshot = Snapshot::new(Arc::new(b), "untitled");
    let dates = [text_setting("created", "D:20260102030405Z")];
    let file_bytes = plot(&snapshot, &["F.Cu"], &dates).remove(0).bytes;
    let file = read(&file_bytes);
    let info = file.info();
    assert_eq!(string(info, "Title").as_deref(), Some("untitled"), "{info}");
    assert_eq!(string(info, "Author").as_deref(), Some("A. Person"), "{info}");
    assert_eq!(string(info, "Subject").as_deref(), Some("Power (rev B)"), "{info}");
    assert_eq!(string(info, "Keywords").as_deref(), Some("psu, 5 V"), "{info}");
    assert_eq!(string(info, "CreationDate").as_deref(), Some("D:20260102030405Z"), "{info}");
    assert_eq!(string(info, "ModDate").as_deref(), Some("D:20260102030405Z"), "{info}");
    // The same job gives the same bytes.
    assert!(plot(&snapshot, &["F.Cu"], &dates)[0].bytes == file_bytes);

    // The job's own settings come first.
    let extra = [
        MULTI,
        text_setting("title", "Ω board"),
        text_setting("author", "B) (Other"),
        text_setting("subject", "S"),
        text_setting("keywords", "k1 k2"),
        text_setting("creator", "release job"),
        text_setting("created", "D:20260102030405Z"),
        text_setting("modified", "D:20260203040506Z"),
    ];
    let files = plot(&snapshot, &["F.Cu", "B.Cu"], &extra);
    let file = read(&files[0].bytes);
    let info = file.info();
    for (key, value) in [
        ("Title", "Ω board"),
        ("Author", "B) (Other"),
        ("Subject", "S"),
        ("Keywords", "k1 k2"),
        ("Creator", "release job"),
        ("CreationDate", "D:20260102030405Z"),
        ("ModDate", "D:20260203040506Z"),
    ] {
        assert_eq!(string(info, key).as_deref(), Some(value), "{key} in {info}");
    }
}

/// The pages of a file drawn by an independent rasteriser.
fn pixels(bytes: &[u8]) -> Vec<Vec<u8>> {
    let pdf = Pdf::new(bytes.to_vec()).unwrap();
    pdf.pages()
        .iter()
        .map(|page| {
            let scale = (4.0 / PT_PER_MM) as f32;
            render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
            )
            .data_as_u8_slice()
            .to_vec()
        })
        .collect()
}

/// Nothing that runs, opens or fetches.
fn no_actions(file: &File) {
    for dict in file.objects.values() {
        for key in ["JavaScript", "JS", "A", "AA", "OpenAction", "Launch", "URI"] {
            assert_eq!(after(dict, key), None, "/{key} in {dict}");
        }
    }
}

// req: REQ_OUT_048
#[test]
fn req_out_048_pdf_with_or_without_component_popups() {
    let snapshot = Snapshot::new(Arc::new(board("popups")), "b");
    let layers = ["F.Cu", "F.Fab", "B.Fab"];
    let fields = ("popup_fields", toml::Value::Array(vec!["mpn".into(), "Nothing".into()]));
    let page = text_setting("page", "board");

    // Off, the default: none.
    for extra in [vec![MULTI, page.clone()], vec![MULTI, page.clone(), ("popups", toml::Value::Boolean(false)), fields.clone()]] {
        let off = plot(&snapshot, &layers, &extra);
        let file = read(&off[0].bytes);
        assert_eq!(file.annotations().concat().len(), 0);
        assert!(file.objects.values().all(|d| !d.contains("/Type /Annot")));
        no_actions(&file);
    }

    // On: one for each component, each on the assembly page of its side.
    let on = plot(&snapshot, &layers, &[MULTI, page.clone(), POPUPS, fields.clone()]);
    let file = read(&on[0].bytes);
    no_actions(&file);
    let annotations = file.annotations();
    assert_eq!(annotations.concat().len(), snapshot.board.footprints.len());
    assert_eq!(annotations.iter().map(Vec::len).collect::<Vec<_>>(), [0, 2, 1]);
    let origin = board_origin(&snapshot.board);
    let mut contents = BTreeMap::new();
    for (index, page) in annotations.iter().enumerate() {
        for &a in page {
            assert!(a.contains("/Subtype /Square"), "{a}");
            let reference = string(a, "T").unwrap();
            let rect = board_rect(&file, index, origin, &array(a, "Rect").unwrap());
            assert!(footprint(&snapshot.board, &reference).pads.iter().all(|p| holds(rect, p.pos)), "{reference}: {rect:?}");
            contents.insert(reference, string(a, "Contents").unwrap());
        }
    }
    assert_eq!(contents["R1"], "Reference: R1\rValue: 10k\rFootprint: lib:R_0402\rMPN: ABC-123");
    assert_eq!(contents["R2"], "Reference: R2\rValue: 1\\2) (x <y> /JS Ω\rFootprint: lib:R_0805\rMPN: RC0805)>>");
    assert_eq!(contents["R10"], "Reference: R10\rValue: 4k7\rFootprint: lib:R_0603");

    // The pop-ups paint nothing.
    let off = plot(&snapshot, &layers, &[MULTI, page.clone()]);
    assert!(pixels(&off[0].bytes) == pixels(&on[0].bytes));

    // One file for each layer: each has all of them.
    for f in plot(&snapshot, &layers, &[POPUPS]) {
        assert_eq!(read(&f.bytes).annotations().concat().len(), 3, "{}", f.name);
    }

    // A corpus board.
    let Some(snapshot) = corpus("pic_programmer", "pic_programmer") else { return };
    let layers = ["F.Cu", "B.Cu", "F.SilkS"];
    let on = plot(&snapshot, &layers, &[MULTI, POPUPS]);
    let file = read(&on[0].bytes);
    let annotations = file.annotations().concat();
    assert_eq!(annotations.len(), snapshot.board.footprints.len());
    let got: BTreeSet<String> = annotations.iter().map(|a| string(a, "T").unwrap()).collect();
    assert_eq!(got, snapshot.board.footprints.iter().map(|f| f.reference.clone()).collect());
    let off = plot(&snapshot, &layers, &[MULTI]);
    assert_eq!(read(&off[0].bytes).annotations().concat().len(), 0);
}

// req: REQ_OUT_048
#[test]
fn req_out_048_pdf_popups_show_the_plotted_variant() {
    let mut b = board("variant");
    let uuid = b.add_variant("alt");
    let r1 = footprint(&b, "R1").uuid.clone();
    let overlay = b.variant_mut(&uuid).unwrap().overlay.entry(r1).or_default();
    overlay.fields.insert("Value".into(), "22k".into());
    let snapshot = Snapshot::new(Arc::new(b), "b");
    let value = |extra: &[(&str, toml::Value)]| {
        let files = plot(&snapshot, &["F.Fab"], extra);
        let file = read(&files[0].bytes);
        let contents: Vec<String> = file.annotations().concat().iter().filter_map(|a| string(a, "Contents")).collect();
        contents.into_iter().find(|c| c.starts_with("Reference: R1\r")).unwrap()
    };
    assert!(value(&[POPUPS]).contains("\rValue: 10k\r"));
    assert!(value(&[POPUPS, text_setting("variant", "alt")]).contains("\rValue: 22k\r"));
}
