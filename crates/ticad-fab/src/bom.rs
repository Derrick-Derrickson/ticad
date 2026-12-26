//! Bill of materials (BOM) generator (REQ_OUT_073, REQ_OUT_074, REQ_LIB_103, ARCH_OUT_006).
//!
//! Builds a format-independent [`BomTable`] (headers and unquoted cell rows) as a pure
//! function of [`Snapshot`] and [`Settings`], omitting components with `exclude_from_bom` set,
//! and renders CSV following [`Quote`] rules.

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::natural_key;
use crate::outputs::{cell, dummy, parse, render, template_schema, Ctx, OutputSpec, Quote, Seg};
use crate::variant::{components_for_output, OutputComponent};
use serde::Deserialize;
use ticad_model::units::Point;
use ticad_model::Footprint;

/// A rendered BOM table (file name, column headers, and unquoted data rows) that CSV and other
/// formats (XLSX, HTML, PDF) can render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomTable {
    pub file: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// A rendered BOM table together with the natural-sorted component references for each row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomRowsWithRefs {
    pub table: BomTable,
    pub row_refs: Vec<Vec<String>>,
}

/// Template-driven BOM CSV generator (`"bom"`).
pub struct BomGenerator;

impl Generator for BomGenerator {
    fn id(&self) -> &str {
        "bom"
    }

    fn settings(&self) -> Schema {
        template_schema().field(
            "origin",
            SettingKind::Text,
            "Coordinate origin: absolute (default), user, placement, or aux",
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let spec = spec_from_settings(settings)?;
        let (table, first_refs) = build_rows_with_refs(snapshot, settings, &spec)?;
        let text = write_csv_with_context(&table, &spec.separator, spec.quote, &first_refs)?;
        sink.push_text(table.file, text);
        Ok(())
    }
}

fn spec_from_settings(settings: &Settings) -> Result<OutputSpec, String> {
    let mut table = settings.to_toml_table();
    table.insert("kind".into(), toml::Value::String("bom".into()));
    table.remove("variant");
    table.remove("not_fitted");
    OutputSpec::deserialize(toml::Value::Table(table)).map_err(|e| e.to_string())
}

/// Build a [`BomTable`] (headers and unquoted rows) as a pure function of `snapshot` and
/// `settings`.
pub fn build_rows(snapshot: &Snapshot, settings: &Settings) -> Result<BomTable, String> {
    let spec = spec_from_settings(settings)?;
    let (table, _) = build_rows_with_refs(snapshot, settings, &spec)?;
    Ok(table)
}

/// Build a [`BomTable`] together with each row's sorted component reference list.
pub fn build_rows_with_component_refs(
    snapshot: &Snapshot,
    settings: &Settings,
) -> Result<BomRowsWithRefs, String> {
    let spec = spec_from_settings(settings)?;
    let view = components_for_output(snapshot, settings)?;
    let (table, row_refs) = build_rows_from_components(&snapshot.name, &view, &spec)?;
    Ok(BomRowsWithRefs { table, row_refs })
}

fn build_rows_with_refs(
    snapshot: &Snapshot,
    settings: &Settings,
    spec: &OutputSpec,
) -> Result<(BomTable, Vec<String>), String> {
    let view = components_for_output(snapshot, settings)?;
    let (table, row_refs) = build_rows_from_components(&snapshot.name, &view, spec)?;
    let first_refs = row_refs
        .into_iter()
        .map(|refs| refs.into_iter().next().unwrap_or_default())
        .collect();
    Ok((table, first_refs))
}

pub(crate) fn render_bom_csv_from_components(
    board_name: &str,
    view: &[OutputComponent],
    spec: &OutputSpec,
) -> Result<(String, String), String> {
    let (table, row_refs) = build_rows_from_components(board_name, view, spec)?;
    let first_refs: Vec<String> = row_refs
        .into_iter()
        .map(|refs| refs.into_iter().next().unwrap_or_default())
        .collect();
    let text = write_csv_with_context(&table, &spec.separator, spec.quote, &first_refs)?;
    Ok((table.file, text))
}

pub(crate) fn build_rows_from_components(
    board_name: &str,
    view: &[OutputComponent],
    spec: &OutputSpec,
) -> Result<(BomTable, Vec<Vec<String>>), String> {
    let cols: Vec<(String, Vec<Seg>)> = spec
        .columns
        .iter()
        .map(|(h, t)| parse(t).map(|s| (h.clone(), s)))
        .collect::<Result<_, _>>()?;
    let group: Vec<Vec<Seg>> = if spec.group_by.is_empty() {
        vec![parse("{ref}")?]
    } else {
        spec.group_by
            .iter()
            .map(|t| parse(t))
            .collect::<Result<_, _>>()?
    };

    // Placement placeholders mean nothing for a BOM row.
    for t in spec
        .columns
        .iter()
        .map(|(_, t)| t)
        .chain(spec.group_by.iter())
        .chain(spec.sort.iter())
    {
        for k in ["{x", "{y", "{y_up", "{rot", "{side", "{layer"] {
            if t.contains(&format!("{k}}}")) || t.contains(&format!("{k}:")) {
                return Err(format!(
                    "{}: {k}}} is a placement placeholder; a BOM row has no position (in \"{t}\")",
                    spec.file
                ));
            }
        }
    }

    let sort = parse(spec.sort.as_deref().unwrap_or("{ref}"))?;
    let file = render(
        &parse(&spec.file)?,
        &Ctx {
            board: board_name,
            parts: &[&dummy()],
            refs_sep: ",",
            origin: Point::ZERO,
        },
    );

    let sep = spec.separator.as_str();
    if spec.quote == Quote::Never
        && spec.refs_separator.contains(sep)
        && spec.columns.iter().any(|(_, t)| t.contains("{refs}"))
    {
        return Err(format!(
            "{}: quote = \"never\" with {{refs}} joined by the column separator \"{sep}\" would split rows; set refs_separator or quote",
            spec.file
        ));
    }

    let parts: Vec<&Footprint> = view
        .iter()
        .filter(|c| !c.exclude_from_bom)
        .map(|c| &c.footprint)
        .filter(|f| !f.reference.is_empty() && !f.reference.starts_with('#'))
        .filter(|f| !spec.skip.iter().any(|a| crate::outputs::matches_filter(f, a)))
        .filter(|f| spec.only.is_empty() || spec.only.iter().any(|a| crate::outputs::matches_filter(f, a)))
        .collect();

    // Columns describing the whole row (vs. each part, which must then agree).
    let row_level: Vec<bool> = spec
        .columns
        .iter()
        .map(|(_, t)| t.contains("{ref}") || t.contains("{refs}") || t.contains("{qty}"))
        .collect();

    let mut groups: Vec<(Vec<String>, Vec<&Footprint>)> = Vec::new();
    for f in &parts {
        let one = [*f];
        let c = Ctx {
            board: board_name,
            parts: &one,
            refs_sep: ",",
            origin: Point::ZERO,
        };
        let k: Vec<String> = group.iter().map(|g| render(g, &c)).collect();
        match groups.iter_mut().find(|(gk, _)| *gk == k) {
            Some((_, v)) => v.push(f),
            None => groups.push((k, vec![f])),
        }
    }

    struct KeyedRow {
        sort_key: Vec<(String, u64)>,
        refs: Vec<String>,
        cells: Vec<String>,
    }

    let mut keyed_rows: Vec<KeyedRow> = Vec::with_capacity(groups.len());
    for (_, mut v) in groups {
        v.sort_by_key(|f| natural_key(&f.reference));
        for (ci, (h, t)) in cols.iter().enumerate() {
            if row_level[ci] {
                continue;
            }
            let vals: Vec<(String, String)> = v
                .iter()
                .map(|f| {
                    let one = [*f];
                    (
                        f.reference.clone(),
                        render(
                            t,
                            &Ctx {
                                board: board_name,
                                parts: &one,
                                refs_sep: ",",
                                origin: Point::ZERO,
                            },
                        ),
                    )
                })
                .collect();
            if vals.iter().any(|(_, x)| *x != vals[0].1) {
                return Err(format!(
                    "{}: column \"{h}\" differs within one row ({}); add it to group_by",
                    spec.file,
                    vals.iter()
                        .map(|(r, x)| format!("{r}={x:?}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }

        let c = Ctx {
            board: board_name,
            parts: &v,
            refs_sep: &spec.refs_separator,
            origin: Point::ZERO,
        };
        let cells: Vec<String> = cols.iter().map(|(_, t)| render(t, &c)).collect();
        let sort_key = natural_key(&render(&sort, &c));
        let refs: Vec<String> = v.iter().map(|f| f.reference.clone()).collect();
        keyed_rows.push(KeyedRow {
            sort_key,
            refs,
            cells,
        });
    }

    keyed_rows.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));

    let headers: Vec<String> = cols.into_iter().map(|(h, _)| h).collect();
    let mut rows = Vec::with_capacity(keyed_rows.len());
    let mut row_refs = Vec::with_capacity(keyed_rows.len());
    for row in keyed_rows {
        row_refs.push(row.refs);
        rows.push(row.cells);
    }

    Ok((
        BomTable {
            file,
            headers,
            rows,
        },
        row_refs,
    ))
}

/// Write a [`BomTable`] as UTF-8 CSV with `\n` line endings using `separator` and [`Quote`] rules.
pub fn write_csv(table: &BomTable, separator: &str, quote: Quote) -> Result<String, String> {
    let empty_refs: Vec<String> = Vec::new();
    write_csv_with_context(table, separator, quote, &empty_refs)
}

fn write_csv_with_context(
    table: &BomTable,
    separator: &str,
    quote: Quote,
    first_refs: &[String],
) -> Result<String, String> {
    let mut out = String::new();
    let head: Vec<String> = table
        .headers
        .iter()
        .map(|h| cell(h, separator, quote))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: header: {e}", table.file))?;
    out.push_str(&head.join(separator));
    out.push('\n');

    for (ri, row) in table.rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(row.len());
        for raw in row {
            let quoted = cell(raw, separator, quote).map_err(|e| {
                let ref_label = first_refs.get(ri).map(String::as_str).unwrap_or("row");
                format!("{}: {}: {e}", table.file, ref_label)
            })?;
            cells.push(quoted);
        }
        out.push_str(&cells.join(separator));
        out.push('\n');
    }
    Ok(out)
}
