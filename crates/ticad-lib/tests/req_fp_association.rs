//! T3.157: the footprint association report (`ticad_lib::assoc`, `inspect.footprint_associations`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

const COMMAND: &str = "inspect.footprint_associations";
const HEADER: &str = "reference\tlibrary item\tlibrary\tsymbol path\tnetlist footprint\tnetlist\tmatch";

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn library_source() -> &'static str {
    r#"(footprint "Part"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -4 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "Part" (at 0 4 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (attr smd)
  (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
  (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#
}

/// One footprint of the test board.
struct Placed<'a> {
    reference: &'a str,
    lib_id: &'a str,
    /// The symbol path; empty for none.
    path: &'a str,
    /// The x of pad 2 in the footprint; the library has 0.8.
    pad2: f64,
    board_only: bool,
}

fn fp<'a>(reference: &'a str, lib_id: &'a str, path: &'a str) -> Placed<'a> {
    Placed { reference, lib_id, path, pad2: 0.8, board_only: false }
}

fn footprint_source(n: usize, p: &Placed) -> String {
    let path = if p.path.is_empty() { String::new() } else { format!("(path \"{}\")", p.path) };
    let attr = if p.board_only { "(attr smd board_only)" } else { "(attr smd)" };
    let id = |k: usize| format!("(uuid \"00000000-0000-0000-{k:04}-{n:012}\")");
    let (u0, u1, u2, u3, u4, u5) = (id(0), id(1), id(2), id(3), id(4), id(5));
    let x = 10 + 8 * n;
    format!(
        r#"(footprint "{lib_id}"
  (layer "F.Cu")
  {u0}
  (at {x} 20)
  (property "Reference" "{reference}" (at 0 -4 0) (layer "F.SilkS") {u1} (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "4k7" (at 0 4 0) (layer "F.Fab") {u2} (effects (font (size 1 1) (thickness 0.15))))
  {path}
  {attr}
  (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") {u3})
  (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") {u4})
  (pad "2" smd rect (at {pad2} 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") {u5})
)
"#,
        lib_id = p.lib_id,
        reference = p.reference,
        pad2 = p.pad2,
    )
}

/// A netlist of (reference, footprint, timestamp) components on the root sheet.
fn netlist_source(comps: &[(&str, &str, &str)]) -> String {
    let comps: String = comps
        .iter()
        .map(|(reference, footprint, stamp)| {
            let footprint = if footprint.is_empty() { String::new() } else { format!("(footprint \"{footprint}\")") };
            format!(
                "(comp (ref \"{reference}\") (value \"4k7\") {footprint} (sheetpath (names \"/\") (tstamps \"/\")) (tstamps \"{stamp}\"))\n"
            )
        })
        .collect();
    format!("(export (version \"E\") (components\n{comps}) (nets))\n")
}

/// A project directory holding the library `CmpLib` (`Part`, and an unreadable `Broken`), the
/// board, and the stored netlist when there is one. The board's footprints are in the order given,
/// the n-th of them with uuid number `numbers[n]`.
fn write_project(dir: &Path, board: &[(usize, Placed)], netlist: Option<&str>) -> PathBuf {
    let pretty = dir.join("CmpLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("Part.kicad_mod"), library_source()).unwrap();
    std::fs::write(pretty.join("Broken.kicad_mod"), "(not a footprint").unwrap();
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table (version 7) (lib (name \"CmpLib\") (type \"KiCad\") (uri \"${KIPRJMOD}/CmpLib.pretty\") (options \"\") (descr \"\")))\n",
    )
    .unwrap();
    let footprints: String = board.iter().map(|(n, p)| footprint_source(*n, p)).collect();
    let pcb = dir.join("b.kicad_pcb");
    std::fs::write(
        &pcb,
        format!(
            r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (13 "F.Paste" user) (5 "F.SilkS" user) (1 "F.Mask" user) (35 "F.Fab" user) (25 "Edge.Cuts" user))
  (net 0 "")
{footprints})
"#
        ),
    )
    .unwrap();
    if let Some(text) = netlist {
        std::fs::write(dir.join("b.ticad.net"), text).unwrap();
    }
    pcb
}

fn numbered(footprints: Vec<Placed>) -> Vec<(usize, Placed)> {
    footprints.into_iter().enumerate().map(|(i, p)| (i + 1, p)).collect()
}

fn open(pcb: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(pcb).unwrap();
    e
}

fn run(e: &mut Engine, p: Params) -> (bool, String) {
    let r = registry().invoke(e, COMMAND, p);
    (!r.is_error, r.text)
}

fn report(e: &mut Engine) -> String {
    let (ok, text) = run(e, Params::new());
    assert!(ok, "{text}");
    text
}

/// The table rows of a text report, without the header.
fn rows(text: &str) -> Vec<Vec<&str>> {
    let mut lines = text.lines().skip_while(|l| *l != HEADER);
    assert_eq!(lines.next(), Some(HEADER), "{text}");
    lines.take_while(|l| l.contains('\t')).map(|l| l.split('\t').collect()).collect()
}

fn row<'a>(text: &'a str, reference: &str) -> Vec<&'a str> {
    let found: Vec<_> = rows(text).into_iter().filter(|r| r[0] == reference).collect();
    assert_eq!(found.len(), 1, "one row for {reference}: {text}");
    found.into_iter().next().unwrap()
}

// req: REQ_LIB_111
#[test]
fn req_lib_111_row_per_footprint_with_library_id_symbol_link_and_match() {
    let dir = TempDir::new("ticad-fp-assoc-rows");
    let board = numbered(vec![
        fp("R1", "CmpLib:Part", "/aaaa"),
        Placed { pad2: 0.9, ..fp("R2", "CmpLib:Part", "/bbbb") },
        Placed { board_only: true, ..fp("TP1", "", "") },
    ]);
    let netlist = netlist_source(&[("R1", "CmpLib:Part", "aaaa"), ("R2", "CmpLib:Part", "bbbb")]);
    let mut e = open(&write_project(&dir.0, &board, Some(&netlist)));
    let rev = e.s().unwrap().rev();

    let spec = registry().get(COMMAND).unwrap().clone();
    assert!(spec.read_only, "a report");
    assert!(spec.long, "it compares every footprint, so it runs as a job");

    let text = report(&mut e);
    assert!(text.starts_with("3 footprints: 1 differ from their library source"), "{text}");
    assert_eq!(
        rows(&text),
        vec![
            vec!["R1", "CmpLib:Part", "found", "/aaaa", "CmpLib:Part", "agrees", "same"],
            vec!["R2", "CmpLib:Part", "found", "/bbbb", "CmpLib:Part", "agrees", "differs (1)"],
            vec!["TP1", "", "no library id", "", "", "board only", "not compared"],
        ],
        "{text}"
    );

    // The same table as CSV, in the reply or in a file whose extension picks the format.
    let csv = "reference,library item,library,symbol path,netlist footprint,netlist,match\n\
               R1,CmpLib:Part,found,/aaaa,CmpLib:Part,agrees,same\n\
               R2,CmpLib:Part,found,/bbbb,CmpLib:Part,agrees,differs (1)\n\
               TP1,,no library id,,,board only,not compared\n";
    let (ok, reply) = run(&mut e, Params::new().text("format", "csv"));
    assert!(ok, "{reply}");
    assert_eq!(reply, csv);
    let file = dir.0.join("assoc.csv");
    let (ok, reply) = run(&mut e, Params::new().text("file", &file.to_string_lossy()));
    assert!(ok && reply.contains("3 rows"), "{reply}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), csv);

    let (ok, reply) = run(&mut e, Params::new().text("format", "xml"));
    assert!(!ok && reply.contains("xml"), "{reply}");
    assert_eq!(e.s().unwrap().rev(), rev, "the report changes nothing");
}

// req: REQ_RUL_187
#[test]
fn req_rul_187_association_states_reported() {
    let dir = TempDir::new("ticad-fp-assoc-states");
    let board = || {
        numbered(vec![
            fp("R1", "CmpLib:Part", "/aaaa"),
            fp("R2", "CmpLib:Gone", "/bbbb"),
            fp("R3", "CmpLib:Broken", "/cccc"),
            fp("R4", "CmpLib:Part", ""),
            Placed { board_only: true, ..fp("R5", "CmpLib:Part", "") },
            fp("R6", "CmpLib:Part", "/ffff"),
            fp("R7", "", ""),
            // Re-annotated in the schematic: the symbol path still links it.
            fp("R8", "CmpLib:Part", "/8888"),
        ])
    };
    let netlist = netlist_source(&[
        ("R1", "CmpLib:Part", "aaaa"),
        ("R2", "CmpLib:Gone", "bbbb"),
        ("R3", "CmpLib:Broken", "cccc"),
        ("R6", "", "ffff"),
        ("R7", "CmpLib:Part", "7777"),
        ("R80", "CmpLib:Part", "8888"),
    ]);
    let pcb = write_project(&dir.0, &board(), Some(&netlist));
    let text = report(&mut open(&pcb));
    let states = |r: &str| {
        let row = row(&text, r);
        (row[2].to_owned(), row[5].to_owned(), row[6].to_owned())
    };
    let is = |library: &str, netlist: &str, matched: &str| (library.to_owned(), netlist.to_owned(), matched.to_owned());
    assert_eq!(states("R1"), is("found", "agrees", "same"), "{text}");
    assert_eq!(states("R2"), is("not found", "agrees", "not compared"), "{text}");
    assert_eq!(states("R3"), is("unreadable", "agrees", "not compared"), "{text}");
    assert_eq!(states("R4"), is("found", "not in netlist", "same"), "{text}");
    assert_eq!(states("R5"), is("found", "board only", "same"), "{text}");
    assert_eq!(states("R6"), is("found", "no footprint given", "same"), "{text}");
    assert_eq!(states("R7"), is("no library id", "differs", "not compared"), "{text}");
    assert_eq!(states("R8"), is("found", "agrees", "same"), "{text}");
    assert!(text.contains("2 library items not found or unreadable"), "{text}");

    // Without a stored netlist there is nothing to agree with; the rest is still reported.
    std::fs::remove_file(dir.0.join("b.ticad.net")).unwrap();
    let text = report(&mut open(&pcb));
    assert_eq!(rows(&text).len(), 8, "{text}");
    assert!(rows(&text).iter().all(|r| r[4].is_empty() && r[5] == "no netlist"), "{text}");
    assert_eq!(row(&text, "R1")[6], "same", "{text}");

    // A netlist that cannot be read is said to be so, not taken as absent.
    std::fs::write(dir.0.join("b.ticad.net"), "(not a netlist").unwrap();
    let text = report(&mut open(&pcb));
    assert!(rows(&text).iter().all(|r| r[5] == "netlist unreadable"), "{text}");
    assert!(text.contains("the stored netlist cannot be read"), "{text}");
}

// req: REQ_RUL_187
#[test]
fn req_rul_187_netlist_footprint_mismatch_marked() {
    let dir = TempDir::new("ticad-fp-assoc-mismatch");
    let board = numbered(vec![
        fp("R1", "CmpLib:Part", "/aaaa"),
        fp("R2", "CmpLib:Part", "/bbbb"),
        fp("R3", "CmpLib:Part", "/cccc"),
    ]);
    // A footprint named without its library agrees, as netlist import has it.
    let netlist = netlist_source(&[("R1", "CmpLib:Other", "aaaa"), ("R2", "CmpLib:Part", "bbbb"), ("R3", "Part", "cccc")]);
    let mut e = open(&write_project(&dir.0, &board, Some(&netlist)));
    let text = report(&mut e);
    assert!(text.contains("1 differ from the netlist"), "{text}");
    assert_eq!(row(&text, "R1"), ["R1", "CmpLib:Part", "found", "/aaaa", "CmpLib:Other", "differs", "same"]);
    assert_eq!(row(&text, "R2")[5], "agrees", "{text}");
    assert_eq!(row(&text, "R3")[4..6], ["Part", "agrees"], "{text}");
}

#[test]
fn association_report_order_is_stable() {
    let footprints = || {
        vec![
            (1, fp("R10", "CmpLib:Part", "")),
            (3, fp("R2", "CmpLib:Gone", "")),
            (4, fp("R1", "CmpLib:Part", "")),
            (5, fp("C3", "CmpLib:Part", "")),
            (2, fp("R2", "CmpLib:Part", "")),
        ]
    };
    let dir = TempDir::new("ticad-fp-assoc-order");
    let first = report(&mut open(&write_project(&dir.0, &footprints(), None)));
    // By reference, numbers as numbers; a repeated reference by uuid.
    let order: Vec<(&str, &str)> = rows(&first).iter().map(|r| (r[0], r[1])).collect();
    assert_eq!(
        order,
        [("C3", "CmpLib:Part"), ("R1", "CmpLib:Part"), ("R2", "CmpLib:Part"), ("R2", "CmpLib:Gone"), ("R10", "CmpLib:Part")],
        "{first}"
    );

    let other = TempDir::new("ticad-fp-assoc-order-reversed");
    let mut reversed = footprints();
    reversed.reverse();
    let mut e = open(&write_project(&other.0, &reversed, None));
    assert_eq!(report(&mut e), first, "the order of the board does not show");
    assert_eq!(report(&mut e), first);

    // A limit cuts the reply and says so; the CSV has every row.
    let (ok, text) = run(&mut e, Params::new().with("limit", ticad_engine::command::Value::Int(2)));
    assert!(ok && rows(&text).len() == 2 && text.contains("3 more footprints"), "{text}");
    let (ok, csv) = run(&mut e, Params::new().text("format", "csv").with("limit", ticad_engine::command::Value::Int(2)));
    assert!(ok && csv.lines().count() == 6, "{csv}");
}
