//! Tests for multi-format BOM rendering: CSV, XLSX, and HTML (ARCH_OUT_006, T2.570).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use ticad_fab::bom::{build_rows, BomTable};
use ticad_fab::bom_formats::{render_bom, write_csv, write_html, write_xlsx, BomFormat};
use ticad_fab::framework::{Settings, Snapshot};
use ticad_fab::outputs::Quote;

fn corpus_board(rel: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(rel);
    ticad_model::load(p).unwrap().0
}

fn sample_table_from_corpus() -> BomTable {
    let board = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let snap = Snapshot::new(Arc::new(board), "pic_programmer");
    let mut settings = Settings::new();
    settings.set("file", toml::Value::String("{board}-bom.csv".into()));
    settings.set(
        "columns",
        toml::Value::Array(vec![
            toml::Value::Array(vec!["Ref".into(), "{refs}".into()]),
            toml::Value::Array(vec!["Qty".into(), "{qty}".into()]),
            toml::Value::Array(vec!["Value".into(), "{value}".into()]),
            toml::Value::Array(vec!["Footprint".into(), "{footprint_name}".into()]),
        ]),
    );
    settings.set(
        "group_by",
        toml::Value::Array(vec!["{value}".into(), "{footprint}".into()]),
    );
    build_rows(&snap, &settings).unwrap()
}

fn special_table() -> BomTable {
    BomTable {
        file: "special-bom.csv".into(),
        headers: vec![
            "Ref".into(),
            "Qty".into(),
            "Value".into(),
            "Package".into(),
            "Notes".into(),
        ],
        rows: vec![
            vec![
                "R1, R2".into(),
                "2".into(),
                "10k".into(),
                "0603".into(),
                "=SUM(B2:B3)".into(),
            ],
            vec![
                "U1".into(),
                "1".into(),
                "MCU <Rev & \"A\">".into(),
                "QFN-32".into(),
                "Test 'quote' & <tag>".into(),
            ],
        ],
    }
}

struct ZipEntry {
    method: u16,
    mod_time: u16,
    mod_date: u16,
    data: Vec<u8>,
}

fn u16_le(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([bytes[off], bytes[off + 1]])
}

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal ZIP reader for verifying XLSX archives produced by `write_xlsx`.
fn read_zip_entries(bytes: &[u8]) -> BTreeMap<String, ZipEntry> {
    let mut entries = BTreeMap::new();
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() && &bytes[pos..pos + 4] == b"PK\x03\x04" {
        assert!(pos + 30 <= bytes.len(), "truncated local file header");
        let method = u16_le(bytes, pos + 8);
        let mod_time = u16_le(bytes, pos + 10);
        let mod_date = u16_le(bytes, pos + 12);
        let crc32 = u32_le(bytes, pos + 14);
        let comp_size = u32_le(bytes, pos + 18) as usize;
        let uncomp_size = u32_le(bytes, pos + 22) as usize;
        let name_len = u16_le(bytes, pos + 26) as usize;
        let extra_len = u16_le(bytes, pos + 28) as usize;
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra_len;
        let data_end = data_start + comp_size;
        assert!(data_end <= bytes.len(), "truncated zip entry data");
        assert_eq!(method, 0, "expected stored zip entry");
        assert_eq!(comp_size, uncomp_size);
        let name = String::from_utf8(bytes[name_start..name_start + name_len].to_vec()).unwrap();
        let data = bytes[data_start..data_end].to_vec();
        assert_eq!(crc32_ieee(&data), crc32, "CRC32 mismatch for {name}");
        entries.insert(
            name,
            ZipEntry {
                method,
                mod_time,
                mod_date,
                data,
            },
        );
        pos = data_end;
    }
    assert!(
        pos + 4 <= bytes.len() && &bytes[pos..pos + 4] == b"PK\x01\x02",
        "expected central directory after local entries"
    );
    entries
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[derive(Debug, PartialEq, Eq)]
struct XlsxCell {
    cell_ref: String,
    cell_type: String,
    value: String,
}

/// Minimal XML reader for `xl/worksheets/sheet1.xml`.
fn read_xlsx_sheet_rows(xml: &str) -> Vec<Vec<XlsxCell>> {
    let mut rows = Vec::new();
    let mut rest = xml;
    while let Some(row_start) = rest.find("<row ") {
        let after_start = &rest[row_start..];
        let gt = after_start.find('>').unwrap();
        let row_end = after_start.find("</row>").unwrap();
        let row_body = &after_start[gt + 1..row_end];

        let mut cells = Vec::new();
        let mut cell_rest = row_body;
        while let Some(c_start) = cell_rest.find("<c ") {
            let after_c = &cell_rest[c_start..];
            let c_tag_end = after_c.find('>').unwrap();
            let attrs = &after_c[3..c_tag_end];
            let c_close = after_c.find("</c>").unwrap();
            let c_inner = &after_c[c_tag_end + 1..c_close];

            let cell_ref = extract_attr(attrs, "r").unwrap_or_default();
            let cell_type = extract_attr(attrs, "t").unwrap_or_else(|| "n".to_string());
            let value = if cell_type == "inlineStr" {
                let t_open = c_inner.find("<t").unwrap();
                let t_gt = c_inner[t_open..].find('>').unwrap() + t_open;
                let t_close = c_inner.find("</t>").unwrap();
                unescape_xml(&c_inner[t_gt + 1..t_close])
            } else {
                let v_open = c_inner.find("<v>").unwrap();
                let v_close = c_inner.find("</v>").unwrap();
                unescape_xml(&c_inner[v_open + 3..v_close])
            };

            cells.push(XlsxCell {
                cell_ref,
                cell_type,
                value,
            });
            cell_rest = &after_c[c_close + 4..];
        }
        rows.push(cells);
        rest = &after_start[row_end + 6..];
    }
    rows
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = attrs.find(&needle)? + needle.len();
    let end = attrs[start..].find('"')? + start;
    Some(attrs[start..end].to_string())
}

fn parse_csv_rows(csv: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = csv.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn count_html_table_rows(html: &str) -> (usize, Vec<usize>) {
    let thead_start = html.find("<thead>").expect("missing <thead>");
    let thead_end = html.find("</thead>").expect("missing </thead>");
    let header_cols = html[thead_start..thead_end].matches("<th ").count();

    let tbody_start = html.find("<tbody>").expect("missing <tbody>");
    let tbody_end = html.find("</tbody>").expect("missing </tbody>");
    let tbody = &html[tbody_start..tbody_end];

    let mut row_cell_counts = Vec::new();
    let mut rest = tbody;
    while let Some(tr_start) = rest.find("<tr") {
        let after_tr = &rest[tr_start..];
        let tr_end = after_tr.find("</tr>").unwrap();
        let tr_body = &after_tr[..tr_end];
        row_cell_counts.push(tr_body.matches("<td").count());
        rest = &after_tr[tr_end + 5..];
    }
    (header_cols, row_cell_counts)
}

#[test]
fn bom_written_as_csv_xlsx_and_html_with_the_same_rows() {
    let table = sample_table_from_corpus();
    assert!(!table.rows.is_empty(), "corpus board should produce BOM rows");

    let csv_bytes = render_bom(&table, BomFormat::Csv).unwrap();
    let xlsx_bytes = render_bom(&table, BomFormat::Xlsx).unwrap();
    let html_bytes = render_bom(&table, BomFormat::Html).unwrap();

    // Verify CSV
    let csv_text = String::from_utf8(csv_bytes).unwrap();
    let csv_rows = parse_csv_rows(&csv_text);
    assert_eq!(csv_rows.len(), 1 + table.rows.len());
    assert_eq!(csv_rows[0], table.headers);
    for (i, expected) in table.rows.iter().enumerate() {
        assert_eq!(&csv_rows[i + 1], expected);
    }

    // Verify XLSX via minimal ZIP + XML reader
    let zip = read_zip_entries(&xlsx_bytes);
    for required in [
        "[Content_Types].xml",
        "_rels/.rels",
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "xl/worksheets/sheet1.xml",
    ] {
        assert!(zip.contains_key(required), "missing XLSX entry {required}");
    }
    let sheet_xml = std::str::from_utf8(&zip["xl/worksheets/sheet1.xml"].data).unwrap();
    let xlsx_rows = read_xlsx_sheet_rows(sheet_xml);
    assert_eq!(xlsx_rows.len(), 1 + table.rows.len());
    assert_eq!(xlsx_rows[0].len(), table.headers.len());
    for (ci, header) in table.headers.iter().enumerate() {
        assert_eq!(&xlsx_rows[0][ci].value, header);
    }
    for (ri, expected) in table.rows.iter().enumerate() {
        assert_eq!(xlsx_rows[ri + 1].len(), expected.len());
        for (ci, val) in expected.iter().enumerate() {
            assert_eq!(&xlsx_rows[ri + 1][ci].value, val);
        }
    }

    // Verify HTML table structure
    let html_text = String::from_utf8(html_bytes).unwrap();
    let (html_header_cols, html_row_counts) = count_html_table_rows(&html_text);
    assert_eq!(html_header_cols, table.headers.len());
    assert_eq!(html_row_counts.len(), table.rows.len());
    for count in html_row_counts {
        assert_eq!(count, table.headers.len());
    }
}

#[test]
fn every_format_is_byte_deterministic() {
    let table = sample_table_from_corpus();

    for fmt in [BomFormat::Csv, BomFormat::Xlsx, BomFormat::Html] {
        let first = render_bom(&table, fmt).unwrap();
        let second = render_bom(&table, fmt).unwrap();
        assert_eq!(
            first, second,
            "format {fmt:?} must be byte-deterministic across runs"
        );
    }

    // Also verify ZIP entries use fixed timestamps for determinism.
    let xlsx = write_xlsx(&table).unwrap();
    let zip = read_zip_entries(&xlsx);
    for (name, entry) in &zip {
        assert_eq!(entry.method, 0, "{name} should use stored method");
        assert_eq!(entry.mod_time, 0, "{name} should have fixed mod_time");
        assert_eq!(entry.mod_date, 0x0021, "{name} should have fixed mod_date");
    }
}

#[test]
fn csv_and_xlsx_escape_leading_equals_as_text() {
    let table = special_table();

    let csv = write_csv(&table, ",", Quote::Needed).unwrap();
    let csv_rows = parse_csv_rows(&csv);
    // Cell starting with '=' is prefixed with '\'' so spreadsheets treat it as text, not formula.
    assert_eq!(csv_rows[1][4], "'=SUM(B2:B3)");

    let xlsx = write_xlsx(&table).unwrap();
    let zip = read_zip_entries(&xlsx);
    let sheet_xml = std::str::from_utf8(&zip["xl/worksheets/sheet1.xml"].data).unwrap();
    assert!(
        !sheet_xml.contains("<f>"),
        "XLSX must not emit formula elements"
    );
    let rows = read_xlsx_sheet_rows(sheet_xml);
    // Qty "2" is numeric ("n"), "0603" stays text ("inlineStr"), "=SUM(B2:B3)" is text ("inlineStr").
    assert_eq!(rows[1][1].cell_type, "n");
    assert_eq!(rows[1][1].value, "2");
    assert_eq!(rows[1][3].cell_type, "inlineStr");
    assert_eq!(rows[1][3].value, "0603");
    assert_eq!(rows[1][4].cell_type, "inlineStr");
    assert_eq!(rows[1][4].value, "=SUM(B2:B3)");
    assert_eq!(rows[2][2].value, "MCU <Rev & \"A\">");
    assert_eq!(rows[2][4].value, "Test 'quote' & <tag>");
}

#[test]
fn html_is_self_contained_sortable_and_escaped() {
    let table = special_table();
    let html = write_html(&table, Some("Board <A & B> BOM"));

    // No external files or network references.
    let lower = html.to_ascii_lowercase();
    for forbidden in ["http://", "https://", "src=", "<link", "@import"] {
        assert!(
            !lower.contains(forbidden),
            "HTML must not contain external reference {forbidden:?}"
        );
    }

    // Escaped title and cell text.
    assert!(html.contains("Board &lt;A &amp; B&gt; BOM"));
    assert!(html.contains("MCU &lt;Rev &amp; &quot;A&quot;&gt;"));
    assert!(html.contains("Test &#39;quote&#39; &amp; &lt;tag&gt;"));
    assert!(html.contains("=SUM(B2:B3)"));

    // Sortable table markup and inline script.
    assert!(html.contains("<table"));
    assert!(html.contains("<script>"));
    assert!(html.contains("aria-sort"));
}
