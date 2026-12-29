//! Net statistics columns of the Nets panel (T3.053, REQ_UI_102, REQ_UI_103, ARCH_UI_010,
//! ARCH_SIG_001): routed length per copper layer, signal delay and die (package) length, all
//! read from [`MetricsCache`], which also feeds the pad, via, unrouted and routed totals.
//!
//! The metrics are computed on the panel's worker thread (UIG-107). A column shows what the
//! metrics hold, so a later model term (delay, package length) appears without a change here.

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use ticad_core::Snapshot;
use ticad_edit::inspect_report::format_length_readout;
use ticad_edit::net_rows::NetRow;
use ticad_model::numeric::LengthUnit;
use ticad_model::par::NoCtx;
use ticad_model::{Board, LayerId};
use ticad_signal::{Fs, MetricsCache, NetMetrics};

use crate::panels::layers::layer_display_name;
use crate::panels::nets::{nm_to_unit_f64, unit_label};
use crate::tr;
use crate::widgets::{CellValue, ColumnKind, TableColumn};

/// Unit of the signal delay column.
const DELAY_UNIT: &str = "ps";

/// A column the net statistics add to the Nets panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetStat {
    /// Routed length on one copper layer; hidden until the user shows it.
    LayerLength(LayerId),
    /// Signal delay of the net: routed copper, via barrels when the board counts them, and the
    /// pad packages.
    Delay,
    /// Die (package) length of the net's pads.
    DieLength,
}

impl NetStat {
    /// Stable table column identifier.
    pub fn column_id(self) -> String {
        match self {
            Self::LayerLength(layer) => format!("length:{}", layer.name()),
            Self::Delay => "delay".to_owned(),
            Self::DieLength => "die_length".to_owned(),
        }
    }

    /// Column title without its unit. `layers` are the board's copper layers and their names.
    pub(crate) fn title(self, layers: &[(LayerId, String)]) -> String {
        match self {
            Self::LayerLength(layer) => {
                let name = layers
                    .iter()
                    .find(|(id, _)| *id == layer)
                    .map_or_else(|| layer.name(), |(_, name)| name.clone());
                tr!(
                    "nets-col-layer-length",
                    context: "Column header: routed length on one copper layer",
                    layer = &name
                )
            }
            Self::Delay => tr!("nets-col-delay", context: "Signal delay column header in Nets panel"),
            Self::DieLength => {
                tr!("nets-col-die-length", context: "Die (package) length column header in Nets panel")
            }
        }
    }

    pub(crate) fn table_column(self, layers: &[(LayerId, String)], unit: LengthUnit) -> TableColumn {
        let unit_text = match self {
            Self::Delay => DELAY_UNIT,
            Self::LayerLength(_) | Self::DieLength => unit_label(unit),
        };
        TableColumn {
            id: self.column_id(),
            title: self.title(layers),
            unit: Some(unit_text.to_owned()),
            kind: ColumnKind::Number,
            editable: false,
            default_width: 110.0,
        }
    }

    pub(crate) fn cell(self, metrics: &NetMetrics, unit: LengthUnit) -> CellValue {
        let length = |nm| CellValue::Number {
            value: nm_to_unit_f64(nm, unit),
            display: format_length_readout(nm, unit),
        };
        match self {
            Self::LayerLength(layer) => {
                length(metrics.length_by_layer.get(&layer).copied().unwrap_or(0))
            }
            Self::Delay => delay_cell(metrics.total_delay_fs()),
            Self::DieLength => length(metrics.package.length),
        }
    }
}

/// Delay in picoseconds, with the femtoseconds the model holds as three decimals.
fn delay_cell(fs: Fs) -> CellValue {
    CellValue::Number {
        value: fs as f64 / 1_000.0,
        display: format!("{}.{:03} {DELAY_UNIT}", fs / 1_000, fs % 1_000),
    }
}

/// The added columns in table order: the shown layer lengths in stack order, delay, die length.
pub(crate) fn stat_columns(
    layers: &[(LayerId, String)],
    shown_layers: &BTreeSet<LayerId>,
) -> Vec<NetStat> {
    layers
        .iter()
        .filter(|(id, _)| shown_layers.contains(id))
        .map(|&(id, _)| NetStat::LayerLength(id))
        .chain([NetStat::Delay, NetStat::DieLength])
        .collect()
}

/// The board's copper layers in stack order, with the names the Layers panel shows.
pub(crate) fn copper_layers(board: &Board) -> Vec<(LayerId, String)> {
    board
        .copper_stack()
        .into_iter()
        .map(|id| (id, layer_display_name(board, id)))
        .collect()
}

/// Take the counts and the routed total of `row` from the metrics, so that every figure in the
/// row has one source.
pub(crate) fn apply_metrics(row: &mut NetRow, metrics: &NetMetrics) {
    row.pad_count = metrics.pad_count;
    row.via_count = metrics.via_count;
    row.unrouted_count = metrics.unrouted_count;
    row.routed_length_nm = metrics.total_length;
}

/// What the cached metrics were built from. The weak pointer keeps the board's address from
/// being reused without keeping the board itself alive.
struct CacheKey {
    board: Weak<Board>,
    rev: u64,
    connectivity: Option<usize>,
}

/// The [`MetricsCache`] of the worker thread, rebuilt when the board it was built from changes,
/// and reused when only the table's filters, units or columns do.
#[derive(Default)]
pub(crate) struct NetStatsCache {
    key: Option<CacheKey>,
    metrics: MetricsCache,
}

impl NetStatsCache {
    /// Metrics of every net of `snapshot`. Call off the UI thread.
    pub(crate) fn metrics(&mut self, snapshot: &Snapshot) -> &MetricsCache {
        let connectivity = snapshot
            .resolved_connectivity()
            .map(|c| std::ptr::from_ref(c) as usize);
        let current = self.key.as_ref().is_some_and(|k| {
            std::ptr::eq(k.board.as_ptr(), Arc::as_ptr(&snapshot.board))
                && k.rev == snapshot.rev
                && k.connectivity == connectivity
        });
        if !current {
            self.metrics = MetricsCache::build(snapshot, &NoCtx).expect("NoCtx cannot be cancelled");
            self.key = Some(CacheKey {
                board: Arc::downgrade(&snapshot.board),
                rev: snapshot.rev,
                connectivity,
            });
        }
        &self.metrics
    }
}

/// The "Layer Columns" menu: one check box per copper layer. Returns the layer the user
/// toggled this frame and whether its column is now shown.
pub(crate) fn layer_columns_menu(
    ui: &mut egui::Ui,
    layers: &[(LayerId, String)],
    shown_layers: &BTreeSet<LayerId>,
) -> Option<(LayerId, bool)> {
    let label = tr!("nets-layer-columns", context: "Menu that shows per-layer length columns");
    let mut toggled = None;
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, menu) = egui::containers::menu::MenuButton::new(label)
        .config(config)
        .ui(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("nets_layer_columns")
                .show(ui, |ui| {
                    for (id, name) in layers {
                        let mut shown = shown_layers.contains(id);
                        if ui.checkbox(&mut shown, name).changed() {
                            toggled = Some((*id, shown));
                        }
                    }
                });
        });
    crate::a11y::label_menu_button(&response, menu.is_some());
    toggled
}
