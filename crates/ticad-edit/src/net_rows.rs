//! Headless net-inspector row model: per-net statistics, sorting, filtering, and grouping
//! (T2.114, REQ_RUL_177, ARCH_UI_010; groundwork for REQ_UI_103).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use ticad_conn::Connectivity;
use ticad_engine::command::Value;
use ticad_engine::Reply;
use ticad_geom::ItemRef;
use ticad_model::board::{glob_match, Board, NetId};
use ticad_model::netclass::classes_of_net;
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::units::Nm;
use ticad_rules::model::{MinOptMax, RuleKind};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;

use crate::inspect_report::format_length_readout;
use crate::params::{ParamSpec, ParamType};
use crate::props::track_length;
use crate::registry::{CommandSpec, Registry};

/// Columns of the Nets panel table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetColumn {
    Name,
    NetClass,
    PadCount,
    ViaCount,
    RoutedLength,
    UnroutedCount,
}

impl NetColumn {
    /// All columns in display order.
    pub const ALL: [NetColumn; 6] = [
        NetColumn::Name,
        NetColumn::NetClass,
        NetColumn::PadCount,
        NetColumn::ViaCount,
        NetColumn::RoutedLength,
        NetColumn::UnroutedCount,
    ];
}

/// A single net's summary row in the Nets inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRow {
    pub net_id: NetId,
    pub name: String,
    pub net_class: String,
    pub pad_count: usize,
    pub via_count: usize,
    pub routed_length_nm: Nm,
    pub unrouted_count: usize,
    pub constraint_value: Option<String>,
}

/// Sort specification for net rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetSort {
    pub col: NetColumn,
    pub descending: bool,
}

/// Grouping mode for net rows (REQ_RUL_177).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NetGroupBy {
    #[default]
    None,
    Column(NetColumn),
    NetClass,
    Constraint(RuleKind),
    UserGroups,
}

/// A user-defined group of nets matched by name patterns (`*` and `?` globs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserNetGroup {
    pub name: String,
    pub patterns: Vec<String>,
}

impl UserNetGroup {
    /// Returns `true` if `net_name` matches any pattern in this group.
    pub fn matches(&self, net_name: &str) -> bool {
        self.patterns
            .iter()
            .any(|pat| !pat.is_empty() && glob_match(pat, net_name))
    }
}

/// Filter criteria for net rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetFilter {
    pub query: String,
    pub net_class: Option<String>,
    pub user_group: Option<String>,
    pub constraint: Option<String>,
}

/// One group of net rows in the projected output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetGroupProjection {
    pub key: String,
    pub rows: Vec<NetRow>,
}

/// Common design-rule constraint kinds offered for grouping/filtering nets.
pub const NET_CONSTRAINT_KINDS: &[RuleKind] = &[
    RuleKind::Clearance,
    RuleKind::TrackWidth,
    RuleKind::ViaDiameter,
    RuleKind::HoleSize,
    RuleKind::DiffPairWidth,
    RuleKind::DiffPairGap,
    RuleKind::Length,
    RuleKind::Delay,
];

/// Build all net rows for `board` in a single linear pass over board items.
pub fn build_net_rows(
    board: &Board,
    conn: Option<&Connectivity>,
    constraint: Option<&RuleKind>,
    unit: LengthUnit,
) -> Vec<NetRow> {
    let net_count = board.nets.len();
    if net_count <= 1 {
        return Vec::new();
    }

    let mut pad_counts = vec![0usize; net_count];
    for fp in board.footprints.iter() {
        for pad in &fp.pads {
            let idx = pad.net.0 as usize;
            if idx < net_count {
                pad_counts[idx] += 1;
            }
        }
    }

    let mut via_counts = vec![0usize; net_count];
    for via in board.vias.iter() {
        let idx = via.net.0 as usize;
        if idx < net_count {
            via_counts[idx] += 1;
        }
    }

    let mut routed_lengths = vec![0i64; net_count];
    for track in board.tracks.iter() {
        let idx = track.net.0 as usize;
        if idx < net_count {
            routed_lengths[idx] = routed_lengths[idx].saturating_add(track_length(track));
        }
    }

    let mut unrouted_counts = vec![0usize; net_count];
    if let Some(c) = conn {
        for edge in &c.ratsnest {
            let idx = edge.net.0 as usize;
            if idx < net_count {
                unrouted_counts[idx] += 1;
            }
        }
    }

    let resolver = constraint.map(|_| Resolver::new(board));

    let mut rows = Vec::with_capacity(net_count - 1);
    for idx in 1..net_count {
        let id = NetId(idx as u32);
        let name = board.net_name(id);
        if name.is_empty() {
            continue;
        }
        let class_indices = classes_of_net(board, id);
        let net_class = if class_indices.is_empty() {
            "Default".to_owned()
        } else {
            class_indices
                .into_iter()
                .map(|ci| board.rules.netclasses()[ci].name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };

        let constraint_value = match (constraint, resolver.as_ref()) {
            (Some(kind), Some(res)) => {
                let subj = Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: id,
                    prims: &[],
                };
                let val = res.value(board, kind, subj, None);
                Some(format_constraint_value(kind, &val, unit))
            }
            _ => None,
        };

        rows.push(NetRow {
            net_id: id,
            name: name.to_owned(),
            net_class,
            pad_count: pad_counts[idx],
            via_count: via_counts[idx],
            routed_length_nm: routed_lengths[idx],
            unrouted_count: unrouted_counts[idx],
            constraint_value,
        });
    }
    rows
}

/// Format a resolved `MinOptMax` constraint value as a human-readable group/cell string.
pub fn format_constraint_value(kind: &RuleKind, v: &MinOptMax, unit: LengthUnit) -> String {
    let fmt = |val: Nm| -> String {
        match kind {
            RuleKind::Delay => format!("{val} ps"),
            RuleKind::ViaCount | RuleKind::ThermalSpokeCount => format!("{val}"),
            RuleKind::SolderPasteRelMargin => format!("{:.2}%", val as f64 / 10_000.0),
            RuleKind::ThermalSpokeAngle => format!("{:.1}°", val as f64 / 1_000.0),
            _ => format_length_single(val, unit),
        }
    };

    match (v.min, v.opt, v.max) {
        (None, None, None) => "Unconstrained".to_owned(),
        (Some(mn), Some(op), None) if mn == op => fmt(mn),
        (Some(mn), Some(op), None) => format!("{} (≥ {})", fmt(op), fmt(mn)),
        (Some(mn), None, None) => format!("≥ {}", fmt(mn)),
        (None, None, Some(mx)) => format!("≤ {}", fmt(mx)),
        (None, Some(op), None) => fmt(op),
        (Some(mn), None, Some(mx)) => format!("{} .. {}", fmt(mn), fmt(mx)),
        (Some(mn), Some(op), Some(mx)) => {
            format!("{} / {} / {}", fmt(mn), fmt(op), fmt(mx))
        }
        (None, Some(op), Some(mx)) => format!("{} (≤ {})", fmt(op), fmt(mx)),
    }
}

fn format_length_single(nm: Nm, unit: LengthUnit) -> String {
    let precision = match unit {
        LengthUnit::Mm => 4,
        LengthUnit::Mil => 2,
        LengthUnit::In => 4,
        LengthUnit::Um => 1,
    };
    let label = match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    };
    let s = format_length(nm, unit, precision);
    let trimmed = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s.as_str()
    };
    format!("{trimmed} {label}")
}

/// Return the first matching user-defined group name for `net_name`, or `"Ungrouped"`.
pub fn match_user_group<'a>(net_name: &str, groups: &'a [UserNetGroup]) -> &'a str {
    groups
        .iter()
        .find(|g| g.matches(net_name))
        .map_or("Ungrouped", |g| g.name.as_str())
}

fn row_matches_filter(
    row: &NetRow,
    filter: &NetFilter,
    user_groups: &[UserNetGroup],
    unit: LengthUnit,
) -> bool {
    if let Some(nc) = &filter.net_class
        && !nc.is_empty()
        && !row.net_class.eq_ignore_ascii_case(nc)
    {
        return false;
    }
    if let Some(ug) = &filter.user_group
        && !ug.is_empty()
        && !match_user_group(&row.name, user_groups).eq_ignore_ascii_case(ug)
    {
        return false;
    }
    if let Some(cv) = &filter.constraint
        && !cv.is_empty()
        && row.constraint_value.as_deref() != Some(cv.as_str())
    {
        return false;
    }

    let q = filter.query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let len_str = format_length_readout(row.routed_length_nm, unit).to_ascii_lowercase();
    let user_grp = match_user_group(&row.name, user_groups).to_ascii_lowercase();
    row.name.to_ascii_lowercase().contains(&q)
        || row.net_class.to_ascii_lowercase().contains(&q)
        || row.pad_count.to_string().contains(&q)
        || row.via_count.to_string().contains(&q)
        || len_str.contains(&q)
        || row.unrouted_count.to_string().contains(&q)
        || row
            .constraint_value
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
        || (!user_groups.is_empty() && user_grp.contains(&q))
}

fn cmp_rows(a: &NetRow, b: &NetRow, col: NetColumn) -> std::cmp::Ordering {
    let ord = match col {
        NetColumn::Name => a
            .name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name)),
        NetColumn::NetClass => a
            .net_class
            .to_ascii_lowercase()
            .cmp(&b.net_class.to_ascii_lowercase())
            .then_with(|| a.net_class.cmp(&b.net_class)),
        NetColumn::PadCount => a.pad_count.cmp(&b.pad_count),
        NetColumn::ViaCount => a.via_count.cmp(&b.via_count),
        NetColumn::RoutedLength => a.routed_length_nm.cmp(&b.routed_length_nm),
        NetColumn::UnroutedCount => a.unrouted_count.cmp(&b.unrouted_count),
    };
    ord.then_with(|| a.name.cmp(&b.name))
}

fn column_group_key(row: &NetRow, col: NetColumn, unit: LengthUnit) -> String {
    match col {
        NetColumn::Name => row.name.clone(),
        NetColumn::NetClass => row.net_class.clone(),
        NetColumn::PadCount => row.pad_count.to_string(),
        NetColumn::ViaCount => row.via_count.to_string(),
        NetColumn::RoutedLength => format_length_readout(row.routed_length_nm, unit),
        NetColumn::UnroutedCount => row.unrouted_count.to_string(),
    }
}

/// Filter, sort, and group `rows` according to `filter`, `sort`, and `group_by`.
pub fn project_net_rows(
    rows: &[NetRow],
    filter: &NetFilter,
    sort: Option<NetSort>,
    group_by: &NetGroupBy,
    user_groups: &[UserNetGroup],
    unit: LengthUnit,
) -> Vec<NetGroupProjection> {
    let mut matching: Vec<NetRow> = rows
        .iter()
        .filter(|r| row_matches_filter(r, filter, user_groups, unit))
        .cloned()
        .collect();

    if let Some(NetSort { col, descending }) = sort {
        matching.sort_by(|a, b| {
            let ord = cmp_rows(a, b, col);
            if descending {
                ord.reverse()
            } else {
                ord
            }
        });
    }

    match group_by {
        NetGroupBy::None => vec![NetGroupProjection {
            key: String::new(),
            rows: matching,
        }],
        NetGroupBy::Column(col) => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                let key = column_group_key(&row, *col, unit);
                groups.entry(key).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::NetClass => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                groups.entry(row.net_class.clone()).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::Constraint(_) => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                let key = row
                    .constraint_value
                    .clone()
                    .unwrap_or_else(|| "Unconstrained".to_owned());
                groups.entry(key).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::UserGroups => {
            let mut buckets: Vec<(String, Vec<NetRow>)> = user_groups
                .iter()
                .map(|g| (g.name.clone(), Vec::new()))
                .collect();
            let mut ungrouped = Vec::new();
            for row in matching {
                if let Some(pos) = user_groups.iter().position(|g| g.matches(&row.name)) {
                    buckets[pos].1.push(row);
                } else {
                    ungrouped.push(row);
                }
            }
            let mut out: Vec<NetGroupProjection> = buckets
                .into_iter()
                .filter(|(_, rows)| !rows.is_empty())
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect();
            if !ungrouped.is_empty() {
                out.push(NetGroupProjection {
                    key: "Ungrouped".to_owned(),
                    rows: ungrouped,
                });
            }
            out
        }
    }
}

/// Output format for `net.report` (T2.155, REQ_RUL_179).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetReportFormat {
    Csv,
    Text,
}

impl NetReportFormat {
    /// Resolve format from an optional explicit format string or fall back to the file extension.
    pub fn resolve(path: &Path, explicit: Option<&str>) -> Result<Self, String> {
        let trimmed = explicit.map(str::trim).unwrap_or("");
        if !trimmed.is_empty() {
            return match trimmed.to_ascii_lowercase().as_str() {
                "csv" => Ok(Self::Csv),
                "text" | "txt" => Ok(Self::Text),
                other => Err(format!(
                    "net.report: unknown format '{other}'; expected csv or text"
                )),
            };
        }
        let is_csv = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        Ok(if is_csv { Self::Csv } else { Self::Text })
    }
}

/// Column metadata in a visible net report table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetReportColumn {
    pub header: String,
    pub is_number: bool,
}

/// One entry in the visible net report table (either a group header or a data row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetReportEntry {
    Group { key: String, count: usize },
    Row(Vec<String>),
}

/// Snapshot of the visible Nets panel table (columns, filter, grouping, and order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetReportTable {
    pub snapshot_rev: u64,
    pub board_path: Option<PathBuf>,
    pub board_ptr: usize,
    pub columns: Vec<NetReportColumn>,
    pub entries: Vec<NetReportEntry>,
}

/// Shared bridge between `NetsPanel` (UI) and `net.report` (command registry).
///
/// When a Nets panel is open for the current board and revision, `net.report` exports its exact
/// visible table; otherwise it builds the default net table from the engine's board snapshot.
#[derive(Clone, Debug, Default)]
pub struct NetReportHandle(Arc<Mutex<Option<NetReportTable>>>);

impl NetReportHandle {
    /// Publish the current visible table from the Nets panel.
    pub fn set(&self, table: NetReportTable) {
        *self.0.lock().unwrap() = Some(table);
    }

    /// Clear the published table (e.g. when no board is open or the panel is hidden).
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }

    /// Returns `true` if a table is currently published.
    pub fn has_table(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    /// Read the currently published visible table, if any.
    pub fn get(&self) -> Option<NetReportTable> {
        self.0.lock().unwrap().clone()
    }
}

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

/// Build the default ungrouped, name-ordered net report table when no Nets panel is attached.
/// Numbers follow UIG-125 (`.` decimal mark, no digit grouping, ASCII `-`).
pub fn build_default_net_report_table(
    board: &Board,
    conn: Option<&Connectivity>,
    unit: LengthUnit,
    snapshot_rev: u64,
    board_path: Option<PathBuf>,
) -> NetReportTable {
    let board_ptr = (board as *const Board) as usize;
    let mut rows = build_net_rows(board, conn, None, unit);
    rows.sort_by(|a, b| cmp_rows(a, b, NetColumn::Name));
    let columns = vec![
        NetReportColumn {
            header: "Net Name".into(),
            is_number: false,
        },
        NetReportColumn {
            header: "Net Class".into(),
            is_number: false,
        },
        NetReportColumn {
            header: "Pads".into(),
            is_number: true,
        },
        NetReportColumn {
            header: "Vias".into(),
            is_number: true,
        },
        NetReportColumn {
            header: format!("Routed Length ({})", unit_label(unit)),
            is_number: true,
        },
        NetReportColumn {
            header: "Unrouted".into(),
            is_number: true,
        },
    ];
    let entries = rows
        .into_iter()
        .map(|r| {
            NetReportEntry::Row(vec![
                r.name,
                r.net_class,
                r.pad_count.to_string(),
                r.via_count.to_string(),
                format_length_readout(r.routed_length_nm, unit),
                r.unrouted_count.to_string(),
            ])
        })
        .collect();
    NetReportTable {
        snapshot_rev,
        board_path,
        board_ptr,
        columns,
        entries,
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let escaped = field.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        field.to_owned()
    }
}

fn push_csv_row(out: &mut String, cells: &[String]) {
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&csv_escape(cell));
    }
    out.push('\n');
}

/// Format `table` as CSV or aligned plain text (REQ_RUL_179).
pub fn format_net_report(table: &NetReportTable, format: NetReportFormat) -> String {
    match format {
        NetReportFormat::Csv => {
            let mut out = String::new();
            let headers: Vec<String> = table.columns.iter().map(|c| c.header.clone()).collect();
            push_csv_row(&mut out, &headers);
            let col_count = table.columns.len().max(1);
            for entry in &table.entries {
                match entry {
                    NetReportEntry::Group { key, count } => {
                        let mut cells = vec![String::new(); col_count];
                        cells[0] = format!("{key} ({count})");
                        push_csv_row(&mut out, &cells);
                    }
                    NetReportEntry::Row(cells) => push_csv_row(&mut out, cells),
                }
            }
            out
        }
        NetReportFormat::Text => {
            let mut widths: Vec<usize> = table
                .columns
                .iter()
                .map(|c| c.header.chars().count())
                .collect();
            for entry in &table.entries {
                if let NetReportEntry::Row(cells) = entry {
                    for (idx, cell) in cells.iter().enumerate() {
                        if let Some(w) = widths.get_mut(idx) {
                            *w = (*w).max(cell.chars().count());
                        }
                    }
                }
            }

            let mut out = String::new();
            // Header row
            for (idx, col) in table.columns.iter().enumerate() {
                if idx > 0 {
                    out.push_str("  ");
                }
                let w = widths[idx];
                let _ = write!(out, "{:<w$}", col.header);
            }
            out.push('\n');
            // Separator row
            for (idx, &w) in widths.iter().enumerate() {
                if idx > 0 {
                    out.push_str("  ");
                }
                for _ in 0..w {
                    out.push('-');
                }
            }
            out.push('\n');

            for entry in &table.entries {
                match entry {
                    NetReportEntry::Group { key, count } => {
                        let _ = writeln!(out, "[{key} ({count})]");
                    }
                    NetReportEntry::Row(cells) => {
                        for (idx, cell) in cells.iter().enumerate() {
                            if idx > 0 {
                                out.push_str("  ");
                            }
                            let w = widths.get(idx).copied().unwrap_or(0);
                            let is_num = table.columns.get(idx).is_some_and(|c| c.is_number);
                            if is_num {
                                let _ = write!(out, "{cell:>w$}");
                            } else {
                                let _ = write!(out, "{cell:<w$}");
                            }
                        }
                        out.push('\n');
                    }
                }
            }
            out
        }
    }
}

/// Write `table` to `path` in the requested (or extension-inferred) format, returning row count.
pub fn write_net_report(
    table: &NetReportTable,
    path: &Path,
    format: Option<NetReportFormat>,
) -> Result<usize, String> {
    let fmt = match format {
        Some(f) => f,
        None => NetReportFormat::resolve(path, None)?,
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("net.report: {}: {err}", path.display()))?;
    }
    let content = format_net_report(table, fmt);
    std::fs::write(path, content)
        .map_err(|err| format!("net.report: {}: {err}", path.display()))?;
    let row_count = table
        .entries
        .iter()
        .filter(|e| matches!(e, NetReportEntry::Row(_)))
        .count();
    Ok(row_count)
}

/// Register the `net.report` command on `r` (T2.155, REQ_RUL_179).
pub fn register_report(r: &mut Registry) -> Result<(), String> {
    let report_handle = r.net_report();
    let units_handle = r.units();
    let mut s = CommandSpec::new("net.report", "Export Net Report");
    s.description =
        "Export the net inspector list as shown (columns, filter, grouping, and order) to a CSV or text report file."
            .into();
    s.keywords = vec![
        "net".into(),
        "report".into(),
        "export".into(),
        "csv".into(),
        "text".into(),
        "inspector".into(),
    ];
    s.menu = Some("File/Export".into());
    s.example = Some("net.report net_report.csv".into());
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text)
            .doc("Output report file path (.csv for CSV, otherwise plain text)."),
        ParamSpec::optional("format", ParamType::Text, Value::Text(String::new()))
            .doc("Optional format override: csv or text (defaults to file extension)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let file = p.str("file").unwrap_or("").trim();
            if file.is_empty() {
                return Reply::error("net.report: file path must not be empty");
            }
            let path = Path::new(file);
            let fmt = match NetReportFormat::resolve(path, p.str("format")) {
                Ok(f) => f,
                Err(err) => return Reply::error(err),
            };
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(err.0),
            };
            let snap_board_ptr = Arc::as_ptr(&snap.board) as usize;
            let snap_board_path = e.board_path();
            let table = match report_handle.get() {
                Some(t)
                    if t.snapshot_rev == snap.rev
                        && t.board_ptr == snap_board_ptr
                        && t.board_path == snap_board_path =>
                {
                    t
                }
                _ => {
                    let unit = units_handle.get().unit;
                    build_default_net_report_table(
                        &snap.board,
                        snap.resolved_connectivity(),
                        unit,
                        snap.rev,
                        snap_board_path,
                    )
                }
            };
            match write_net_report(&table, path, Some(fmt)) {
                Ok(count) => Reply::text(format!(
                    "exported {count} net row(s) to {}",
                    path.display()
                )),
                Err(err) => Reply::error(err),
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_net_group_matches_globs() {
        let g = UserNetGroup {
            name: "USB".into(),
            patterns: vec!["USB_*".into(), "OTG_?".into()],
        };
        assert!(g.matches("USB_D+"));
        assert!(g.matches("OTG_A"));
        assert!(!g.matches("GND"));
    }

    #[test]
    fn empty_board_produces_no_net_rows() {
        let b = Board::new();
        let rows = build_net_rows(&b, None, None, LengthUnit::Mm);
        assert!(rows.is_empty());
    }

    #[test]
    fn net_report_ignores_stale_bridge_from_different_board_at_same_rev() {
        let mut reg = Registry::new();
        register_report(&mut reg).unwrap();
        let handle = reg.net_report();

        let dir = std::env::temp_dir().join(format!("ticad_net_report_stale_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let out_csv = dir.join("out.csv");

        let mut engine = ticad_engine::Engine::new();
        engine
            .new_board(&dir.join("board.kicad_pcb"), 2, &[], None)
            .unwrap();
        let snap = engine.snapshot().unwrap();

        // Publish a fake table with the same snapshot_rev but a different board_ptr / path.
        handle.set(NetReportTable {
            snapshot_rev: snap.rev,
            board_path: Some(dir.join("other.kicad_pcb")),
            board_ptr: (Arc::as_ptr(&snap.board) as usize).wrapping_add(1),
            columns: vec![NetReportColumn {
                header: "Stale".into(),
                is_number: false,
            }],
            entries: vec![NetReportEntry::Row(vec!["STALE_NET".into()])],
        });

        let mut params = ticad_engine::command::Params::default();
        params
            .0
            .insert("file".into(), Value::Text(out_csv.display().to_string()));
        let reply = reg.invoke(&mut engine, "net.report", params);
        assert!(!reply.is_error, "net.report failed: {}", reply.text);

        let csv = std::fs::read_to_string(&out_csv).unwrap();
        assert!(!csv.contains("STALE_NET"), "must not use stale table from another board");
        assert!(csv.starts_with("Net Name,Net Class,Pads,Vias,Routed Length (mm),Unrouted\n"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
