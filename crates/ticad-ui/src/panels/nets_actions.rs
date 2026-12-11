//! Nets panel highlight and report export actions (T2.155, REQ_RUL_178, REQ_RUL_179,
//! ARCH_UI_010).

use std::path::Path;

use ticad_edit::net_rows::{
    format_net_report, write_net_report, NetReportColumn, NetReportEntry, NetReportFormat,
    NetReportTable,
};

use crate::app::ShellState;
use crate::widgets::{ColumnKind, DisplayEntry, ItemTableState, TableModel};

/// Convert the currently visible Nets panel table (`model` + `table_state.entries()`) into a
/// [`NetReportTable`] preserving the exact columns, filter, grouping, and row order.
pub fn table_to_net_report(
    model: &TableModel,
    table_state: &ItemTableState,
    snapshot_rev: u64,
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
        snapshot_rev,
        columns,
        entries,
    }
}

/// Publish the visible Nets panel table to the shared [`NetReportHandle`] so `net.report FILE`
/// from the command line, `tl`, or MCP exports the exact table as shown.
pub fn sync_net_report_bridge(
    state: &ShellState,
    model: &TableModel,
    table_state: &ItemTableState,
    snapshot_rev: u64,
) {
    if let Some(handle) = &state.net_report_handle {
        handle.set(table_to_net_report(model, table_state, snapshot_rev));
    }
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
