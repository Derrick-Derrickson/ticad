//! User-defined outputs: templates, grouping, ordering and the errors that keep a BOM honest.
use std::path::Path;
use ticad_fab::outputs::{load, render_output, Config, OutputSpec};

fn board() -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    ticad_model::load(p).unwrap().0
}

fn spec(toml_src: &str) -> OutputSpec {
    let c: Config = toml::from_str(toml_src).unwrap();
    c.outputs.into_iter().next().unwrap()
}

#[test]
fn example_configs_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/outputs");
    for f in ["bom-basic.toml", "assembly-bom-cpl.toml"] {
        let c = load(&root.join(f)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(c.outputs.len(), 2, "{f}");
        let b = board();
        for o in &c.outputs {
            render_output(&b, "pic", o).unwrap_or_else(|e| panic!("{f}: {e}"));
        }
    }
}

#[test]
fn bom_groups_counts_and_orders_naturally() {
    let mut b = board();
    // Mark one resistor DNP: still on the BOM, counted 0.
    let i = b.footprints.iter().position(|f| f.reference == "R1").unwrap();
    b.footprints[i].attrs.dnp = true;
    let s = spec(
        r#"[[output]]
file = "{board}-bom.csv"
group_by = ["{value}", "{footprint}"]
columns = [["Qty", "{qty}"], ["Refs", "{refs}"], ["Value", "{value}"]]
"#,
    );
    let (file, text) = render_output(&b, "pic", &s).unwrap();
    assert_eq!(file, "pic-bom.csv");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Qty,Refs,Value");
    // Every part appears once; refs inside a row in natural order.
    let total: usize = lines[1..].iter().map(|l| l.split(',').next().unwrap().parse::<usize>().unwrap()).sum();
    let parts = b.footprints.iter().filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#') && !f.attrs.exclude_from_bom).count();
    assert_eq!(total, parts - 1, "DNP R1 counts 0");
    for l in &lines[1..] {
        let refs: Vec<&str> = l.trim_matches('"').split('"').nth(1).map_or(vec![], |r| r.split(',').collect());
        for w in refs.windows(2) {
            let n = |r: &str| r.trim_start_matches(char::is_alphabetic).parse::<u32>().unwrap_or(0);
            if w[0].chars().next() == w[1].chars().next() {
                assert!(n(w[0]) <= n(w[1]), "{l}");
            }
        }
    }
    // Byte-identical on a second run.
    assert_eq!(render_output(&b, "pic", &s).unwrap().1, text);
}

#[test]
fn a_column_that_differs_within_a_row_is_an_error() {
    let mut b = board();
    let (a, c) = {
        let mut v: Vec<usize> = (0..b.footprints.len()).filter(|&i| b.footprints[i].value == b.footprints.iter().find(|f| f.reference == "R1").unwrap().value).collect();
        v.truncate(2);
        (v[0], v[1])
    };
    b.footprints[a].set_prop("mpn", "AAA");
    b.footprints[c].set_prop("mpn", "BBB");
    let s = spec(
        r#"[[output]]
file = "bom.csv"
group_by = ["{value}", "{footprint}"]
columns = [["Refs", "{refs}"], ["Value", "{value}"], ["MPN", "{field:mpn}"]]
"#,
    );
    let e = render_output(&b, "pic", &s).unwrap_err();
    assert!(e.contains("MPN") && e.contains("AAA") && e.contains("BBB"), "{e}");
    // Grouping by it splits the row instead.
    let s = spec(
        r#"[[output]]
file = "bom.csv"
group_by = ["{value}", "{footprint}", "{field:mpn}"]
columns = [["Refs", "{refs}"], ["Value", "{value}"], ["MPN", "{field:mpn|n/a}"]]
"#,
    );
    let (_, t) = render_output(&b, "pic", &s).unwrap();
    assert!(t.contains(",AAA") && t.contains(",BBB") && t.contains("n/a"), "{t}");
}

#[test]
fn bad_templates_are_rejected() {
    let b = board();
    for (bad, why) in [
        ("{nope}", "unknown placeholder"),
        ("{field}", "field name"),
        ("{value:x}", "takes no argument"),
        ("{x:4}", "precision"),
        ("{side:Top}", "TOP|BOTTOM"),
    ] {
        let s = spec(&format!("[[output]]\nfile = \"f\"\nkind = \"placement\"\ncolumns = [[\"A\", \"{bad}\"]]\n"));
        let e = render_output(&b, "pic", &s).unwrap_err();
        assert!(e.contains(why), "{bad}: {e}");
    }
    let s = spec("[[output]]\nfile = \"f\"\nquote = \"never\"\ncolumns = [[\"Refs\", \"{refs}\"]]\n");
    assert!(render_output(&b, "pic", &s).unwrap_err().contains("refs_separator"));
    // Placement placeholders in a BOM, and cells that would need quotes under quote = never.
    let s = spec("[[output]]\nfile = \"f\"\ncolumns = [[\"X\", \"{x}\"]]\n");
    assert!(render_output(&b, "pic", &s).unwrap_err().contains("placement placeholder"));
    let s = spec("[[output]]\nfile = \"f\"\nkind = \"placement\"\nquote = \"never\"\ncolumns = [[\"V\", \"{value},x\"]]\n");
    assert!(render_output(&b, "pic", &s).unwrap_err().contains("never"));
    // Unknown keys in the config are errors too.
    assert!(toml::from_str::<Config>("[[output]]\nfile = \"f\"\ncolums = []\n").is_err());
}

#[test]
fn placement_coordinates_and_sides() {
    let b = board();
    let s = spec(
        r#"[[output]]
file = "cpl.csv"
kind = "placement"
quote = "never"
columns = [["Ref", "{ref}"], ["X", "{x:.4}"], ["Y", "{y_up:.4}"], ["Side", "{side:Top|Bottom}"], ["Rot", "{rot}"]]
"#,
    );
    let (_, t) = render_output(&b, "pic", &s).unwrap();
    let f = b.footprints.iter().find(|f| f.reference == "C1").unwrap();
    let want = format!("C1,{:.4},{:.4},", f.pos.x as f64 / 1e6, -(f.pos.y as f64) / 1e6);
    assert!(t.lines().any(|l| l.starts_with(&want)), "{want}\n{t}");
}

// req: REQ_LIB_051
#[test]
fn placement_output_omits_footprints_excluded_from_pos_files() {
    let mut b = board();
    let i = b.footprints.iter().position(|f| f.reference == "C1").unwrap();
    assert!(ticad_fab::position_csv(&b).lines().any(|l| l.starts_with("\"C1\",")));
    b.footprints[i].attrs.exclude_from_pos_files = true;
    let csv = ticad_fab::position_csv(&b);
    assert!(!csv.lines().any(|l| l.starts_with("\"C1\",")), "{csv}");
    assert!(csv.lines().any(|l| l.starts_with("\"C2\",")), "other parts stay");
    let s = spec(
        r#"[[output]]
file = "cpl.csv"
kind = "placement"
quote = "never"
skip = ["exclude_from_pos_files"]
columns = [["Ref", "{ref}"]]
"#,
    );
    let (_, t) = render_output(&b, "pic", &s).unwrap();
    assert!(!t.lines().any(|l| l == "C1") && t.lines().any(|l| l == "C2"), "{t}");
}

#[test]
fn value_renders_without_a_value_field_and_without_a_variant() {
    // Legacy (fp_text value ...) footprints carry the value only on `value`, with no "Value" field.
    let mut b = board();
    let with = render_output(&b, "pic", &spec(BOM_VALUE)).unwrap().1;
    for f in b.footprints.iter_mut() {
        f.fields.retain(|x| x.name != "Value");
    }
    let without = render_output(&b, "pic", &spec(BOM_VALUE)).unwrap().1;
    assert_eq!(with, without);
    assert!(b.footprints.iter().any(|f| !f.value.is_empty()));
    assert!(without.lines().skip(1).any(|l| !l.starts_with(",")), "{without}");
}

const BOM_VALUE: &str = r#"[[output]]
file = "bom.csv"
group_by = ["{value}", "{footprint}"]
columns = [["Value", "{value}"], ["Refs", "{refs}"]]
"#;
