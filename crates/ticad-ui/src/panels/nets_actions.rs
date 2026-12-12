//! Nets panel highlight and report export actions (T2.155, REQ_RUL_178, REQ_RUL_179,
//! ARCH_UI_010).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_edit::net_rows::{
    format_net_report, write_net_report, NetReportColumn, NetReportEntry, NetReportFormat,
    NetReportTable,
};

use crate::app::ShellState;
use crate::widgets::{ColumnKind, DisplayEntry, ItemTableState, SortSpec, TableModel};

/// Cache key for [`sync_net_report_bridge`] so the report table is only rebuilt when the
/// underlying board/revision, table model, or projection state (filter/sort/grouping) changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetReportCacheKey {
    board_ptr: usize,
    board_path: Option<PathBuf>,
    snapshot_rev: u64,
    model_version: u64,
    filter: String,
    sort: Option<SortSpec>,
    group_by: Option<usize>,
    collapsed_groups: HashSet<String>,
}

/// Convert the currently visible Nets panel table (`model` + `table_state.entries()`) into a
/// [`NetReportTable`] preserving the exact columns, filter, grouping, and row order.
pub fn table_to_net_report(
    model: &TableModel,
    table_state: &ItemTableState,
    snapshot: &Snapshot,
    board_path: Option<PathBuf>,
) -> NetReportTable {
    let columns = model
        .columns
        .iter()
        .map(|col| NetReportColumn {
            header: col.header_label(),
            is_number: col.kind == ColumnKind::Number,
        })
        .collect();

    let entries = table_state
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            DisplayEntry::Group { key, count, .. } => Some(NetReportEntry::Group {
                key: key.clone(),
                count: *count,
            }),
            DisplayEntry::Row { row_idx } => model.rows.get(*row_idx).map(|row| {
                NetReportEntry::Row(
                    row.cells
                        .iter()
                        .map(|cell| cell.display_str().to_owned())
                        .collect(),
                )
            }),
        })
        .collect();

    NetReportTable {
        snapshot_rev: snapshot.rev,
        board_path,
        board_ptr: Arc::as_ptr(&snapshot.board) as usize,
        columns,
        entries,
    }
}

/// Publish the visible Nets panel table to the shared [`NetReportHandle`] so `net.report FILE`
/// from the command line, `tl`, or MCP exports the exact table as shown.
///
/// Rebuilds and publishes only when the board identity, snapshot revision, model version, or
/// table projection (`filter`, `sort`, `group_by`, `collapsed_groups`) changes, or when the
/// handle was cleared (e.g. after hiding the panel).
pub fn sync_net_report_bridge(
    state: &ShellState,
    model: &TableModel,
    table_state: &ItemTableState,
    snapshot: &Snapshot,
    cache_key: &mut Option<NetReportCacheKey>,
) {
    let Some(handle) = &state.net_report_handle else {
        return;
    };
    let key = NetReportCacheKey {
        board_ptr: Arc::as_ptr(&snapshot.board) as usize,
        board_path: state.board_path.clone(),
        snapshot_rev: snapshot.rev,
        model_version: model.version,
        filter: table_state.filter.clone(),
        sort: table_state.sort,
        group_by: table_state.group_by,
        collapsed_groups: table_state.collapsed_groups.clone(),
    };
    if cache_key.as_ref() == Some(&key) && handle.has_table() {
        return;
    }
    handle.set(table_to_net_report(
        model,
        table_state,
        snapshot,
        state.board_path.clone(),
    ));
    *cache_key = Some(key);
}

/// Format a [`NetReportTable`] as CSV or plain text.
pub fn format_net_report_from_table(table: &NetReportTable, format: NetReportFormat) -> String {
    format_net_report(table, format)
}

/// Export a [`NetReportTable`] to `path` in CSV or plain text format.
pub fn export_net_report(
    table: &NetReportTable,
    path: &Path,
    format: Option<NetReportFormat>,
) -> Result<usize, String> {
    write_net_report(table, path, format)
}
