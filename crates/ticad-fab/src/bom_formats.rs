//! Multi-format BOM renderers: CSV, XLSX, and self-contained HTML (ARCH_OUT_006).
//!
//! Renders a [`BomTable`] produced by [`crate::bom::build_rows`] into:
//! - CSV with leading `=` escaped as text,
//! - XLSX (minimal single-sheet OOXML package in a deterministic stored ZIP),
//! - HTML (self-contained document with a keyboard-accessible sortable table).

use std::fmt::Write as _;

use crate::bom::BomTable;
use crate::outputs::{cell, Quote};

/// Output format for [`render_bom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BomFormat {
    Csv,
    Xlsx,
    Html,
}

/// Render a [`BomTable`] into bytes in the requested [`BomFormat`].
pub fn render_bom(table: &BomTable, format: BomFormat) -> Result<Vec<u8>, String> {
    match format {
        BomFormat::Csv => write_csv(table, ",", Quote::Needed).map(String::into_bytes),
        BomFormat::Xlsx => write_xlsx(table),
        BomFormat::Html => Ok(write_html(table, None).into_bytes()),
    }
}

/// Write a [`BomTable`] as UTF-8 CSV with `\n` line endings, escaping cells that start with `=`.
pub fn write_csv(table: &BomTable, separator: &str, quote: Quote) -> Result<String, String> {
    let mut out = String::new();
    let head: Vec<String> = table
        .headers
        .iter()
        .map(|h| csv_text_cell(h, separator, quote))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: header: {e}", table.file))?;
    out.push_str(&head.join(separator));
    out.push('\n');

    for (ri, row) in table.rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(row.len());
        for raw in row {
            let quoted = csv_text_cell(raw, separator, quote)
                .map_err(|e| format!("{}: row {}: {e}", table.file, ri + 1))?;
            cells.push(quoted);
        }
        out.push_str(&cells.join(separator));
        out.push('\n');
    }
    Ok(out)
}

fn csv_text_cell(raw: &str, separator: &str, quote: Quote) -> Result<String, String> {
    if raw.starts_with('=') {
        let escaped = format!("'{raw}");
        cell(&escaped, separator, quote)
    } else {
        cell(raw, separator, quote)
    }
}

/// Write a [`BomTable`] as a minimal single-sheet `.xlsx` archive with typed cells and fixed
/// ZIP timestamps.
pub fn write_xlsx(table: &BomTable) -> Result<Vec<u8>, String> {
    let sheet_xml = build_sheet_xml(table);

    let content_types = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
        "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
        "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
        "<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>",
        "<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
        "</Types>",
    );

    let root_rels = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>",
        "</Relationships>",
    );

    let workbook_xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
        "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
        "<sheets><sheet name=\"BOM\" sheetId=\"1\" r:id=\"rId1\"/></sheets>",
        "</workbook>",
    );

    let workbook_rels = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/>",
        "</Relationships>",
    );

    write_stored_zip(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook_xml.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet_xml.as_bytes()),
    ])
}

fn build_sheet_xml(table: &BomTable) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         <sheetData>",
    );

    // Header row (row 1): always text.
    xml.push_str("<row r=\"1\">");
    for (ci, h) in table.headers.iter().enumerate() {
        let cell_ref = format!("{}{}", col_name(ci), 1);
        write_inline_str_cell(&mut xml, &cell_ref, h);
    }
    xml.push_str("</row>");

    // Data rows (row 2..).
    for (ri, row) in table.rows.iter().enumerate() {
        let row_num = ri + 2;
        let _ = write!(xml, "<row r=\"{row_num}\">");
        for (ci, raw) in row.iter().enumerate() {
            let cell_ref = format!("{}{}", col_name(ci), row_num);
            if is_numeric_cell(raw) {
                let _ = write!(xml, "<c r=\"{cell_ref}\" t=\"n\"><v>{raw}</v></c>");
            } else {
                write_inline_str_cell(&mut xml, &cell_ref, raw);
            }
        }
        xml.push_str("</row>");
    }

    xml.push_str("</sheetData></worksheet>");
    xml
}

fn write_inline_str_cell(xml: &mut String, cell_ref: &str, text: &str) {
    let escaped = escape_xml(text);
    let _ = write!(
        xml,
        "<c r=\"{cell_ref}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{escaped}</t></is></c>"
    );
}

fn col_name(mut index: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = (index % 26) as u8;
        chars.push((b'A' + rem) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

/// Returns `true` only for plain decimal numbers without leading zeros (so e.g. `"0603"` stays
/// text, and formulas starting with `'='` stay text).
fn is_numeric_cell(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    if unsigned.is_empty() {
        return false;
    }
    let (int_part, frac_part) = match unsigned.split_once('.') {
        Some((i, f)) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            (i, Some(f))
        }
        None => (unsigned, None),
    };
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if int_part.len() > 1 && int_part.starts_with('0') {
        return false;
    }
    let _ = frac_part;
    s.parse::<f64>().is_ok_and(f64::is_finite)
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Write a deterministic ZIP archive using Store (method 0) and fixed DOS timestamp 1980-01-01 00:00.
fn write_stored_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    const DOS_TIME_ZERO: u16 = 0x0000;
    const DOS_DATE_EPOCH: u16 = 0x0021; // 1980-01-01

    struct CentralRecord<'a> {
        name: &'a [u8],
        crc: u32,
        size: u32,
        offset: u32,
    }

    let mut out = Vec::new();
    let mut central = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| format!("zip entry name too long: {name}"))?;
        let size = u32::try_from(data.len())
            .map_err(|_| format!("zip entry too large: {name}"))?;
        let offset = u32::try_from(out.len())
            .map_err(|_| "zip archive exceeds 4 GiB limit".to_string())?;
        let crc = crc32_ieee(data);

        // Local file header (30 bytes + name)
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: Store (0)
        out.extend_from_slice(&DOS_TIME_ZERO.to_le_bytes());
        out.extend_from_slice(&DOS_DATE_EPOCH.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes()); // compressed size
        out.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.push(CentralRecord {
            name: name_bytes,
            crc,
            size,
            offset,
        });
    }

    let cd_offset =
        u32::try_from(out.len()).map_err(|_| "zip archive exceeds 4 GiB limit".to_string())?;

    for rec in &central {
        let name_len = u16::try_from(rec.name.len()).map_err(|_| "name too long".to_string())?;
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: Store
        out.extend_from_slice(&DOS_TIME_ZERO.to_le_bytes());
        out.extend_from_slice(&DOS_DATE_EPOCH.to_le_bytes());
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&rec.size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.offset.to_le_bytes());
        out.extend_from_slice(rec.name);
    }

    let cd_size = u32::try_from(out.len() - cd_offset as usize)
        .map_err(|_| "central directory too large".to_string())?;
    let count = u16::try_from(central.len()).map_err(|_| "too many zip entries".to_string())?;

    // End of central directory record (22 bytes)
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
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

/// Write a [`BomTable`] as a self-contained HTML5 document with an inline sortable table.
pub fn write_html(table: &BomTable, title: Option<&str>) -> String {
    let heading = title.unwrap_or("Bill of Materials");
    let escaped_title = escape_html(heading);

    let mut out = String::new();
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{escaped_title}</title>\n\
         <style>\n\
         :root {{ color-scheme: light dark; font-family: system-ui, -apple-system, sans-serif; }}\n\
         body {{ margin: 1.5rem; line-height: 1.4; }}\n\
         h1 {{ font-size: 1.25rem; margin: 0 0 1rem; }}\n\
         table {{ border-collapse: collapse; width: 100%; font-size: 0.9rem; }}\n\
         th, td {{ border: 1px solid #8884; padding: 0.4rem 0.6rem; text-align: left; }}\n\
         thead th {{ cursor: pointer; user-select: none; background: #8882; white-space: nowrap; }}\n\
         thead th:focus-visible {{ outline: 2px solid currentColor; outline-offset: -2px; }}\n\
         tbody tr:nth-child(even) {{ background: #8881; }}\n\
         </style>\n</head>\n<body>\n<h1>{escaped_title}</h1>\n\
         <table id=\"bom-table\">\n<thead>\n<tr>"
    );

    for (ci, header) in table.headers.iter().enumerate() {
        let escaped = escape_html(header);
        let _ = write!(
            out,
            "<th scope=\"col\" tabindex=\"0\" role=\"columnheader\" aria-sort=\"none\" data-col=\"{ci}\">{escaped}</th>"
        );
    }
    out.push_str("</tr>\n</thead>\n<tbody>\n");

    for row in &table.rows {
        out.push_str("<tr>");
        for cell_val in row {
            let escaped = escape_html(cell_val);
            let _ = write!(out, "<td>{escaped}</td>");
        }
        out.push_str("</tr>\n");
    }

    out.push_str(
        "</tbody>\n</table>\n<script>\n\
         (function () {\n\
           var table = document.getElementById('bom-table');\n\
           if (!table) return;\n\
           var headers = table.querySelectorAll('thead th');\n\
           var tbody = table.querySelector('tbody');\n\
           function sortBy(colIndex, dir) {\n\
             var rows = Array.prototype.slice.call(tbody.querySelectorAll('tr'));\n\
             rows.sort(function (a, b) {\n\
               var av = (a.children[colIndex] && a.children[colIndex].textContent) || '';\n\
               var bv = (b.children[colIndex] && b.children[colIndex].textContent) || '';\n\
               var an = Number(av);\n\
               var bn = Number(bv);\n\
               var cmp;\n\
               if (av.trim() !== '' && bv.trim() !== '' && isFinite(an) && isFinite(bn)) {\n\
                 cmp = an - bn;\n\
               } else {\n\
                 cmp = av.localeCompare(bv, undefined, { numeric: true, sensitivity: 'base' });\n\
               }\n\
               return dir === 'ascending' ? cmp : -cmp;\n\
             });\n\
             rows.forEach(function (r) { tbody.appendChild(r); });\n\
           }\n\
           headers.forEach(function (th, idx) {\n\
             function toggle() {\n\
               var cur = th.getAttribute('aria-sort');\n\
               var next = cur === 'ascending' ? 'descending' : 'ascending';\n\
               headers.forEach(function (h) { h.setAttribute('aria-sort', 'none'); });\n\
               th.setAttribute('aria-sort', next);\n\
               sortBy(idx, next);\n\
             }\n\
             th.addEventListener('click', toggle);\n\
             th.addEventListener('keydown', function (ev) {\n\
               if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); toggle(); }\n\
             });\n\
           });\n\
         })();\n\
         </script>\n</body>\n</html>\n",
    );
    out
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
