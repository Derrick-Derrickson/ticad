//! Drawing-sheet border and title block overlay (REQ_UI_021, ARCH_REND_004).
//!
//! Emits the outer sheet boundary, inner margin border, and bottom-right title block with
//! stage 1 title-block fields (`title`, `revision`, `date`, `company`, `comments`, and sheet
//! format) when `editor.sheet_visible()` is `true`.

use super::{OverlayProvider, push_scaled_label};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayPrimitive, OverlayToken, StrokePattern};

const NM_PER_MM: f64 = 1_000_000.0;
const DEFAULT_MARGIN_MM: f64 = 10.0;
const TITLE_BLOCK_WIDTH_MM: f64 = 110.0;
const TITLE_BLOCK_HEIGHT_MM: f64 = 34.0;
const TEXT_HEIGHT_MM: f64 = 4.5;

/// Overlay provider that draws the board's drawing-sheet border and title block.
pub struct SheetProvider;

impl OverlayProvider for SheetProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if !editor.sheet_visible() {
            return;
        }
        let board = &snapshot.board;
        let (w_nm, h_nm) = board.sheet.effective_size();
        let w_mm = w_nm as f64 / NM_PER_MM;
        let h_mm = h_nm as f64 / NM_PER_MM;
        if !w_mm.is_finite() || !h_mm.is_finite() || w_mm <= 0.0 || h_mm <= 0.0 {
            return;
        }

        let border_color: OverlayColor = OverlayToken::Ratsnest.into();
        let text_color: OverlayColor = OverlayToken::Origin.into();

        // Outer sheet boundary at (0, 0) .. (w_mm, h_mm).
        out.push(OverlayPrimitive::Rect {
            min_mm: (0.0, 0.0),
            max_mm: (w_mm, h_mm),
            stroke: Some(border_color),
            fill: None,
            width_px: 1.5,
            pattern: StrokePattern::Solid,
        });

        let margin = DEFAULT_MARGIN_MM.min(w_mm * 0.15).min(h_mm * 0.15);
        let inner_min = (margin, margin);
        let inner_max = (w_mm - margin, h_mm - margin);
        let inner_w = inner_max.0 - inner_min.0;
        let inner_h = inner_max.1 - inner_min.1;
        if inner_w <= 0.0 || inner_h <= 0.0 {
            return;
        }

        // Inner drawing margin border.
        out.push(OverlayPrimitive::Rect {
            min_mm: inner_min,
            max_mm: inner_max,
            stroke: Some(border_color),
            fill: None,
            width_px: 1.0,
            pattern: StrokePattern::Solid,
        });

        // Title block in bottom-right corner inside the inner margin.
        let tb_w = TITLE_BLOCK_WIDTH_MM.min(inner_w * 0.65);
        let tb_h = TITLE_BLOCK_HEIGHT_MM.min(inner_h * 0.35);
        if tb_w <= 4.0 || tb_h <= 4.0 {
            return;
        }
        let tb_min = (inner_max.0 - tb_w, inner_max.1 - tb_h);
        let tb_max = inner_max;

        out.push(OverlayPrimitive::Rect {
            min_mm: tb_min,
            max_mm: tb_max,
            stroke: Some(border_color),
            fill: None,
            width_px: 1.0,
            pattern: StrokePattern::Solid,
        });

        let rows = 4;
        let row_h = tb_h / rows as f64;
        for i in 1..rows {
            let y = tb_min.1 + row_h * i as f64;
            out.line(
                (tb_min.0, y),
                (tb_max.0, y),
                border_color,
                1.0,
                StrokePattern::Solid,
            );
        }

        let vars = &board.vars;
        let pad_x = (tb_w * 0.03).min(2.0);
        let pad_y = (row_h * 0.18).min(1.5);
        let label_h = TEXT_HEIGHT_MM.min(row_h * 0.72);

        let title_line = if vars.title.trim().is_empty() {
            "Title: -".to_owned()
        } else {
            format!("Title: {}", vars.title.trim())
        };
        let company_rev = match (vars.company.trim(), vars.revision.trim()) {
            ("", "") => "Company: -  Rev: -".to_owned(),
            (c, "") => format!("Company: {c}"),
            ("", r) => format!("Rev: {r}"),
            (c, r) => format!("{c}  Rev: {r}"),
        };
        let date_sheet = if vars.date.trim().is_empty() {
            format!("Sheet: {}", board.sheet.format())
        } else {
            format!("Date: {}  Sheet: {}", vars.date.trim(), board.sheet.format())
        };
        let comments: Vec<String> = vars
            .comments
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| {
                let t = c.trim();
                (!t.is_empty()).then(|| format!("C{}: {t}", idx + 1))
            })
            .collect();
        let comment_line = if comments.is_empty() {
            String::new()
        } else {
            comments.join(" | ")
        };

        let lines = [
            title_line,
            company_rev,
            date_sheet,
            comment_line,
        ];
        for (row, text) in lines.into_iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            let at_mm = (tb_min.0 + pad_x, tb_min.1 + row_h * row as f64 + pad_y);
            push_scaled_label(out, view, at_mm, label_h, text, text_color, None);
        }
    }
}
