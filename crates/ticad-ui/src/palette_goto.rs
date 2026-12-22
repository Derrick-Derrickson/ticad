//! Command palette `@` go-to mode (T2.080, REQ_UI_039, UIG-080).
//!
//! Typing `@` first in the command palette switches it to go-to mode, matching components,
//! nets, pads, markers, and coordinates. For large boards, name matching runs off the UI
//! thread via the shared job scheduler so the UI thread stays under 1 ms (UIG-107).

use crate::app::ShellState;
use crate::tokens::Tokens;
use std::sync::mpsc;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::goto::{search_goto, search_goto_cancellable, GotoCandidate, GotoTargetKind};

/// Boards with more total items (tracks + vias + pads + footprints + nets + zones) than this
/// run go-to name matching off the UI thread.
const LARGE_BOARD_THRESHOLD: usize = 500;

fn exceeds_large_board_threshold(board: &ticad_model::Board) -> bool {
    let base = board.tracks.len()
        + board.vias.len()
        + board.footprints.len()
        + board.nets.len()
        + board.zones.len();
    if base > LARGE_BOARD_THRESHOLD {
        return true;
    }
    let pad_count: usize = board.footprints.iter().map(|fp| fp.pads.len()).sum();
    base + pad_count > LARGE_BOARD_THRESHOLD
}

/// One rendered row in palette `@` go-to mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GotoRow {
    pub kind: GotoTargetKind,
    pub target: String,
    pub display: String,
    pub detail: String,
}

impl From<GotoCandidate> for GotoRow {
    fn from(c: GotoCandidate) -> Self {
        Self {
            kind: c.kind,
            target: c.target,
            display: c.display,
            detail: c.detail,
        }
    }
}

/// State for palette `@` go-to mode, including off-UI-thread search results for large boards.
pub struct PaletteGotoState {
    matches: Vec<GotoRow>,
    last_query: Option<String>,
    last_snap_rev: Option<u64>,
    generation: u64,
    searching: bool,
    rx: Option<mpsc::Receiver<(u64, String, Vec<GotoRow>)>>,
}

impl Default for PaletteGotoState {
    fn default() -> Self {
        Self::new()
    }
}

impl PaletteGotoState {
    pub fn new() -> Self {
        Self {
            matches: Vec::new(),
            last_query: None,
            last_snap_rev: None,
            generation: 0,
            searching: false,
            rx: None,
        }
    }

    /// Returns `true` when `query` activates palette go-to mode (starts with `@`).
    pub fn is_goto_query(query: &str) -> bool {
        query.starts_with('@')
    }

    pub fn matches(&self) -> &[GotoRow] {
        &self.matches
    }

    pub fn is_searching(&self) -> bool {
        self.searching
    }

    pub fn clear(&mut self) {
        self.matches.clear();
        self.last_query = None;
        self.last_snap_rev = None;
        self.searching = false;
        self.rx = None;
    }

    /// Poll for completed background go-to search results. Returns `true` if `matches` changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        let mut updated = false;
        while let Ok((gen_id, _q, rows)) = rx.try_recv() {
            if gen_id == self.generation {
                self.matches = rows;
                self.searching = false;
                updated = true;
            }
        }
        updated
    }

    /// Refresh go-to matches for `query` against `state.snapshot`, running off the UI thread
    /// when the board exceeds [`LARGE_BOARD_THRESHOLD`].
    pub fn refresh(&mut self, state: &ShellState, query: &str, ctx: Option<&egui::Context>) {
        if !Self::is_goto_query(query) {
            self.clear();
            return;
        }
        let snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        if self.last_query.as_deref() == Some(query) && self.last_snap_rev == snap_rev {
            return;
        }
        self.last_query = Some(query.to_string());
        self.last_snap_rev = snap_rev;
        self.generation = self.generation.saturating_add(1);

        let Some(snap) = state.snapshot.clone() else {
            self.matches.clear();
            self.searching = false;
            return;
        };

        let units = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<ticad_edit::Registry>()
                    .map(|r| r.units().get())
            })
            .unwrap_or_default();

        if !exceeds_large_board_threshold(&snap.board) {
            self.searching = false;
            self.rx = None;
            self.matches = search_goto(&snap, query, units)
                .into_iter()
                .map(GotoRow::from)
                .collect();
            return;
        }

        // Large board: run matching off the UI thread (UIG-107).
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.searching = true;
        let gen_id = self.generation;
        let query_owned = query.to_string();
        let ctx_opt = ctx.cloned();
        let snap_arc: Arc<Snapshot> = snap;
        state.jobs().spawn(
            ticad_core::jobs::JobClass::Interactive,
            "palette.goto",
            move |cancel| {
                let Some(candidates) =
                    search_goto_cancellable(&snap_arc, &query_owned, units, || cancel.cancelled())
                else {
                    return;
                };
                let rows: Vec<GotoRow> = candidates.into_iter().map(GotoRow::from).collect();
                if !cancel.cancelled() {
                    let _ = tx.send((gen_id, query_owned, rows));
                    if let Some(c) = ctx_opt {
                        c.request_repaint();
                    }
                }
            },
        );
    }
}

pub(crate) fn kind_label(kind: GotoTargetKind) -> String {
    match kind {
        GotoTargetKind::Coordinate => crate::tr!(
            "palette-goto-kind-coord",
            context: "Kind badge in palette go-to mode for a coordinate"
        ),
        GotoTargetKind::Reference => crate::tr!(
            "palette-goto-kind-ref",
            context: "Kind badge in palette go-to mode for a component reference"
        ),
        GotoTargetKind::Net => crate::tr!(
            "palette-goto-kind-net",
            context: "Kind badge in palette go-to mode for a net"
        ),
        GotoTargetKind::Pad => crate::tr!(
            "palette-goto-kind-pad",
            context: "Kind badge in palette go-to mode for a pad"
        ),
        GotoTargetKind::Marker => crate::tr!(
            "palette-goto-kind-marker",
            context: "Kind badge in palette go-to mode for a DRC marker"
        ),
    }
}

/// Draw one go-to target row in the command palette; returns `true` when clicked.
pub(crate) fn draw_goto_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    row: &GotoRow,
    selected: bool,
    row_h: f32,
) -> bool {
    let width = ui.available_width();
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
    let badge = kind_label(row.kind);

    resp.widget_info(|| {
        let mut label = format!("[{badge}] {}", row.display);
        if !row.detail.is_empty() {
            label.push_str(&format!(" — {}", row.detail));
        }
        egui::WidgetInfo::labeled(egui::Role::Button, true, label)
    });

    let bg = if selected {
        tokens.sel_bg
    } else if resp.hovered() {
        tokens.bg_view_alt
    } else {
        tokens.bg_tooltip
    };
    ui.painter().rect_filled(rect, tokens.radius, bg);

    let fg_primary = if selected {
        tokens.sel_fg
    } else {
        tokens.fg_text
    };
    let fg_secondary = if selected {
        tokens.sel_fg
    } else {
        tokens.fg_inactive
    };

    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(tokens.space_m, tokens.space_s * 0.5)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );

    child_ui.label(
        egui::RichText::new(badge)
            .font(tokens.text_small.clone())
            .color(fg_secondary),
    );
    child_ui.label(
        egui::RichText::new(&row.display)
            .font(tokens.text_body.clone())
            .color(fg_primary),
    );
    if !row.detail.is_empty() {
        child_ui.label(
            egui::RichText::new(&row.detail)
                .font(tokens.text_small.clone())
                .color(fg_secondary),
        );
    }

    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::CommandPalette;
    use ticad_edit::commands::registry;
    use ticad_engine::Engine;
    use ticad_model::board::{Board, NetId, Pad, PadKind, PadShape, UnusedLayers};
    use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
    use ticad_model::layer::{LayerId, LayerSet};
    use ticad_model::pad::{FabProperty, MaskPaste};
    use ticad_model::padstack::Padstack;
    use ticad_model::units::Point;

    fn make_shell_with_board(footprint_count: usize) -> ShellState {
        let mut b = Board::new();
        b.nets = Arc::new(vec![String::new(), "VCC".into()]);
        for i in 0..footprint_count {
            let pos = Point::mm((i as f64) * 5.0, 10.0);
            let pad = Pad {
                number: "1".into(),
                kind: PadKind::Smd,
                shape: PadShape::Rect,
                pos,
                angle: 0.0,
                size: (500_000, 500_000),
                drill: None,
                layers: LayerSet::single(LayerId::F_CU),
                net: NetId(1),
                clearance: None,
                mask_margin: None,
                mask_paste: MaskPaste::default(),
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                zone_connect: None,
                thermal_gap: None,
                thermal_bridge_width: None,
                thermal_bridge_angle: None,
                pin_function: None,
                pin_type: None,
                pad_to_die: None,
                pad_to_die_delay: None,
                fab_property: FabProperty::None,
                uuid: ticad_model::uuids::new_uuid(),
            };
            let fp = Footprint {
                lib_id: "Test:IC".into(),
                reference: format!("U{}", i + 1),
                value: "IC".into(),
                pos,
                angle: 0.0,
                layer: LayerId::F_CU,
                locked: false,
                pads: vec![pad],
                graphics: Vec::new(),
                barcodes: Vec::new(),
                mask_paste: MaskPaste::default(),
                zones: Vec::new(),
                private_layers: Vec::new(),
                net_tie_groups: Vec::new(),
                jumper_groups: Vec::new(),
                attrs: Attrs {
                    mount: MountType::Smd,
                    ..Attrs::default()
                },
                description: String::new(),
                keywords: String::new(),
                datasheet: String::new(),
                fields: Vec::new(),
                component_class: Vec::new(),
                heights: Heights::default(),
                overrides: FootprintOverrides::default(),
                sheet_path: String::new(),
                symbol_path: String::new(),
                embed_orientation: None,
                uuid: ticad_model::uuids::new_uuid(),
            };
            b.footprints.push(fp);
        }
        let mut engine = Engine::new();
        engine.set_dispatch(Arc::new(registry()));
        engine.set_jobs(Arc::new(ticad_core::jobs::Jobs::new(2)));
        let snap = Arc::new(Snapshot::new(1, Arc::new(b)));
        engine.session = Some(ticad_core::Session::from_snapshot(&snap, None));
        let mut state = ShellState::new(
            ticad_engine::handle::EngineHandle::spawn(engine),
            crate::live::Live::default(),
        );
        let _ = state.poll_changes();
        state
    }

    #[test]
    fn palette_at_prefix_switches_to_goto_mode_and_matches() {
        let state = make_shell_with_board(3);
        let mut pal = CommandPalette::new();
        pal.open();
        pal.set_query("@U2");
        pal.refresh_matches(&state);
        assert!(pal.is_goto_mode());
        assert!(pal.goto_matches().iter().any(|r| r.display == "U2"));
    }

    #[test]
    fn large_board_goto_matching_runs_off_ui_thread() {
        let state = make_shell_with_board(LARGE_BOARD_THRESHOLD + 50);
        let mut goto = PaletteGotoState::new();
        goto.refresh(&state, "@U520", None);
        assert!(goto.is_searching(), "large board must dispatch search off UI thread");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while goto.is_searching() && std::time::Instant::now() < deadline {
            if goto.poll() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!goto.is_searching());
        assert!(goto.matches().iter().any(|r| r.display == "U520"));
    }

    #[test]
    fn many_tracks_few_footprints_board_runs_off_ui_thread() {
        let mut b = Board::new();
        b.nets = Arc::new(vec![String::new(), "VCC".into()]);
        for i in 0..=LARGE_BOARD_THRESHOLD {
            b.tracks.push(ticad_model::board::Track {
                geom: ticad_model::board::TrackGeom::Segment {
                    a: Point::mm(i as f64, 0.0),
                    b: Point::mm((i + 1) as f64, 0.0),
                },
                width: 250_000,
                layer: LayerId::F_CU,
                net: NetId(1),
                locked: false,
                uuid: ticad_model::uuids::new_uuid(),
            });
        }
        let mut engine = Engine::new();
        engine.set_dispatch(Arc::new(registry()));
        engine.set_jobs(Arc::new(ticad_core::jobs::Jobs::new(2)));
        let snap = Arc::new(Snapshot::new(1, Arc::new(b)));
        engine.session = Some(ticad_core::Session::from_snapshot(&snap, None));
        let mut state = ShellState::new(
            ticad_engine::handle::EngineHandle::spawn(engine),
            crate::live::Live::default(),
        );
        let _ = state.poll_changes();

        let mut goto = PaletteGotoState::new();
        goto.refresh(&state, "@VCC", None);
        assert!(
            goto.is_searching(),
            "board with few footprints but many tracks must dispatch search off UI thread"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while goto.is_searching() && std::time::Instant::now() < deadline {
            if goto.poll() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!goto.is_searching());
        assert!(goto.matches().iter().any(|r| r.display == "VCC"));
    }
}
