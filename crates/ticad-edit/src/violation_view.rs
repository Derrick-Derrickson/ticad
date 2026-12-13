//! Headless violation browser model: `ViolationSource` trait, snapshot-backed source,
//! severity filtering, type/rule grouping, and selection/framing helpers (T2.156,
//! REQ_RUL_154, REQ_RUL_155, ARCH_UI_017).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use ticad_core::Snapshot;
use ticad_drc::{Severity, Violation, ViolationKey, ViolationState};
use ticad_engine::markers::{any_from_snapshot as markers_any_from_snapshot, Marker};
use ticad_engine::Reply;
use ticad_model::{Board, LayerId, Nm, Point, Rect};

use crate::overlays::markers::marker_selection_id;
use crate::selection::{Selection, SelectionHandle};
use crate::state::{EditorState, ViewState};
use crate::ViewHandle;
use crate::view::ViewportSize;
use crate::view_fit::{selection_bounds, DEFAULT_FIT_MARGIN};

/// Minimum framing extent (nm) around a point violation so zooming never collapses to zero.
const MIN_FRAME_EXTENT_NM: Nm = 2_000_000;

/// Single row produced by a [`ViolationSource`] for the Violations panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViolationRow {
    pub key: ViolationKey,
    pub selection_id: String,
    pub kind: String,
    pub rule: String,
    pub severity: Severity,
    pub objects: Vec<String>,
    pub object_uuids: Vec<String>,
    pub location: Point,
    pub layer: Option<LayerId>,
    pub waived: bool,
    pub bounds: Vec<Rect>,
    pub required: Option<Nm>,
    pub actual: Option<Nm>,
}

/// Abstract source of DRC violations for the Violations panel (T2.156, ARCH_UI_017).
///
/// Implemented here over the snapshot's DRC results (`SnapshotViolationSource`); part B's
/// violation store (`ARCH_DRC_008`) implements the same trait.
pub trait ViolationSource: Send + Sync {
    fn violations(&self, snapshot: &Snapshot) -> Vec<ViolationRow>;
}

/// Default [`ViolationSource`] reading DRC results attached to a [`Snapshot`].
///
/// Reads the snapshot's [`ticad_engine::markers::MarkerStore`] (batch or online incremental)
/// when present, falling back to [`Snapshot::violations`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SnapshotViolationSource;

impl ViolationSource for SnapshotViolationSource {
    fn violations(&self, snapshot: &Snapshot) -> Vec<ViolationRow> {
        if let Some(store) = markers_any_from_snapshot(snapshot) {
            return store.iter().map(row_from_marker).collect();
        }
        if let Some(list) = snapshot.violations() {
            return list
                .iter()
                .map(|v| row_from_violation(snapshot, v))
                .collect();
        }
        Vec::new()
    }
}

fn row_from_marker(m: &Marker) -> ViolationRow {
    let rule = if m.rule.is_empty() {
        m.kind.to_owned()
    } else {
        m.rule.clone()
    };
    ViolationRow {
        key: m.key.clone(),
        selection_id: marker_selection_id(&m.key),
        kind: m.kind.to_owned(),
        rule,
        severity: m.severity,
        objects: m.items.clone(),
        object_uuids: m.key.item_uuids.clone(),
        location: m.pos,
        layer: m.layer,
        waived: m.state == ViolationState::Waived,
        bounds: m.boxes.clone(),
        required: m.required,
        actual: m.actual,
    }
}

fn row_from_violation(snapshot: &Snapshot, v: &Violation) -> ViolationRow {
    let key = v.key();
    let objects: Vec<String> = v
        .items
        .iter()
        .map(|item| ticad_drc::describe(&snapshot.board, *item))
        .collect();
    let mut bounds: Vec<Rect> = Vec::new();
    if !v.item_uuids.is_empty() {
        let mut temp_sel = Selection::new();
        temp_sel.replace(v.item_uuids.iter().cloned());
        if let Some(obj_rect) = selection_bounds(snapshot, &temp_sel) {
            bounds.push(obj_rect);
        }
    }
    if bounds.is_empty() {
        bounds.push(Rect::from_points(v.pos, v.pos));
    }
    let rule = if v.rule.is_empty() {
        v.kind.to_owned()
    } else {
        v.rule.clone()
    };
    ViolationRow {
        selection_id: marker_selection_id(&key),
        key,
        kind: v.kind.to_owned(),
        rule,
        severity: v.severity,
        objects,
        object_uuids: v.item_uuids.clone(),
        location: v.pos,
        layer: v.layer,
        waived: v.state == ViolationState::Waived,
        bounds,
        required: v.required,
        actual: v.actual,
    }
}

/// Severity and waiver filter for violation rows (REQ_RUL_154).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeverityFilter {
    pub show_errors: bool,
    pub show_warnings: bool,
    pub show_ignored: bool,
    pub show_waived: bool,
}

impl Default for SeverityFilter {
    fn default() -> Self {
        Self {
            show_errors: true,
            show_warnings: true,
            show_ignored: true,
            show_waived: true,
        }
    }
}

impl SeverityFilter {
    /// Returns `true` when `row` passes the active severity and waiver toggles.
    pub fn matches(&self, row: &ViolationRow) -> bool {
        if row.waived && !self.show_waived {
            return false;
        }
        match row.severity {
            Severity::Error => self.show_errors,
            Severity::Warning => self.show_warnings,
            Severity::Ignore => self.show_ignored,
        }
    }
}

/// Grouping mode for violation rows (REQ_RUL_154).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViolationGroupBy {
    None,
    #[default]
    TypeAndRule,
    Type,
    Rule,
    Severity,
}

/// Compute the group header key for `row` under `mode`.
pub fn group_key(row: &ViolationRow, mode: ViolationGroupBy) -> String {
    match mode {
        ViolationGroupBy::None => String::new(),
        ViolationGroupBy::TypeAndRule => {
            if row.rule == row.kind || row.rule.is_empty() {
                row.kind.clone()
            } else {
                format!("{} — {}", row.kind, row.rule)
            }
        }
        ViolationGroupBy::Type => row.kind.clone(),
        ViolationGroupBy::Rule => row.rule.clone(),
        ViolationGroupBy::Severity => match row.severity {
            Severity::Error => "Error".to_owned(),
            Severity::Warning => "Warning".to_owned(),
            Severity::Ignore => "Ignore".to_owned(),
        },
    }
}

/// Filter `rows` by `severity` and an optional case-insensitive substring `query`.
pub fn filter_violations(
    rows: &[ViolationRow],
    severity: &SeverityFilter,
    query: &str,
) -> Vec<ViolationRow> {
    let q = query.trim().to_ascii_lowercase();
    rows.iter()
        .filter(|row| severity.matches(row))
        .filter(|row| {
            if q.is_empty() {
                return true;
            }
            row.kind.to_ascii_lowercase().contains(&q)
                || row.rule.to_ascii_lowercase().contains(&q)
                || row
                    .objects
                    .iter()
                    .any(|o| o.to_ascii_lowercase().contains(&q))
        })
        .cloned()
        .collect()
}

/// Select the violation's objects and marker in `editor.selection` (REQ_RUL_155, UIG-061).
pub fn select_violation_objects(editor: &mut EditorState, rows: &[&ViolationRow]) -> bool {
    let mut ids = BTreeSet::new();
    for row in rows {
        ids.insert(row.selection_id.clone());
        for uuid in &row.object_uuids {
            if !uuid.is_empty() {
                ids.insert(uuid.clone());
            }
        }
    }
    let changed = editor.selection.replace(ids);
    if changed && let Some(sh) = editor.shared_selection() {
        sh.replace(editor.selection.items().to_vec());
    }
    changed
}

/// Compute the framing rectangle for one or more violation rows on `snapshot` (REQ_RUL_155).
pub fn frame_violation_bounds(rows: &[&ViolationRow], snapshot: &Snapshot) -> Option<Rect> {
    if rows.is_empty() {
        return None;
    }
    let mut rect = Rect::EMPTY;

    let mut uuids = Vec::new();
    for row in rows {
        for b in &row.bounds {
            if !b.is_empty() {
                rect = rect.union(b);
            }
        }
        for uuid in &row.object_uuids {
            if !uuid.is_empty() {
                uuids.push(uuid.clone());
            }
        }
    }

    if !uuids.is_empty() {
        let mut temp_sel = Selection::new();
        temp_sel.replace(uuids);
        if let Some(obj_rect) = selection_bounds(snapshot, &temp_sel) {
            rect = rect.union(&obj_rect);
        }
    }

    if rect.is_empty() {
        for row in rows {
            rect = rect.union(&Rect::from_points(row.location, row.location));
        }
    }

    if rect.is_empty() {
        return None;
    }

    let min_w = rect.width().max(MIN_FRAME_EXTENT_NM);
    let min_h = rect.height().max(MIN_FRAME_EXTENT_NM);
    let c = rect.center();
    Some(Rect::from_points(
        Point::new(c.x - min_w / 2, c.y - min_h / 2),
        Point::new(c.x + min_w / 2, c.y + min_h / 2),
    ))
}

/// Compute a framed [`ViewState`] zooming to the selected violation(s) (REQ_RUL_155).
pub fn frame_violation_view(
    view: &ViewState,
    rows: &[&ViolationRow],
    snapshot: &Snapshot,
    viewport: ViewportSize,
    margin_fraction: f64,
) -> Option<ViewState> {
    let rect = frame_violation_bounds(rows, snapshot)?;
    Some(view.fit_rect(rect, viewport, margin_fraction))
}

/// Default framing helper using [`DEFAULT_FIT_MARGIN`].
pub fn frame_violation_view_default(
    view: &ViewState,
    rows: &[&ViolationRow],
    snapshot: &Snapshot,
    viewport: ViewportSize,
) -> Option<ViewState> {
    frame_violation_view(view, rows, snapshot, viewport, DEFAULT_FIT_MARGIN)
}

type ViolationNavSnapshot = (u64, Vec<ViolationRow>);

/// Thread-safe handle sharing the Violations panel's current ordered rows with
/// `drc.next` and `drc.prev` (T2.159, REQ_RUL_157).
#[derive(Clone, Debug, Default)]
pub struct ViolationNavHandle {
    inner: Arc<Mutex<Option<ViolationNavSnapshot>>>,
}

impl ViolationNavHandle {
    /// Publish the panel's visible violation rows in display order for `snapshot_rev`.
    pub fn set(&self, snapshot_rev: u64, rows: Vec<ViolationRow>) {
        *self.inner.lock().unwrap() = Some((snapshot_rev, rows));
    }

    /// Clear any published panel order (e.g. when the panel is closed or no board is open).
    pub fn clear(&self) {
        *self.inner.lock().unwrap() = None;
    }

    /// Return the published panel rows if they match `snapshot_rev`.
    pub fn rows_for(&self, snapshot_rev: u64) -> Option<Vec<ViolationRow>> {
        self.inner
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(rev, _)| *rev == snapshot_rev)
            .map(|(_, rows)| rows.clone())
    }
}

/// Resolve the effective severity of `row` against `board.custom_rules`,
/// `board.rules.ignored`, and `board.rules.rule_severities` (T2.159, REQ_RUL_164).
///
/// Returns `None` when the violation type or rule is currently set to `ignore` and
/// should be hidden.
pub fn effective_row_severity(row: &ViolationRow, board: &Board) -> Option<Severity> {
    if !board.custom_rules.trim().is_empty() {
        let rules = ticad_rules::RuleSet::parse(&board.custom_rules);
        if let Some(rule) = rules.iter().find(|r| r.name == row.rule) {
            return match rule.severity {
                Severity::Ignore => None,
                sev => Some(sev),
            };
        }
    }
    if board.rules.ignored.iter().any(|k| k == &row.kind) {
        return None;
    }
    if let Some(sev_str) = board.rules.rule_severities.get(&row.kind) {
        return match ticad_drc::config::parse_severity(sev_str) {
            Some(Severity::Ignore) => None,
            Some(sev) => Some(sev),
            None => Some(row.severity),
        };
    }
    Some(row.severity)
}

/// Return the target name to pass to `check.severity` for `row` on `board`
/// (custom rule name if `row.rule` exists in `board.custom_rules`, otherwise `row.kind`).
pub fn severity_command_target(row: &ViolationRow, board: &Board) -> String {
    if !board.custom_rules.trim().is_empty() {
        let rules = ticad_rules::RuleSet::parse(&board.custom_rules);
        if rules.iter().any(|r| r.name == row.rule) {
            return row.rule.clone();
        }
    }
    row.kind.clone()
}

/// Step to the next (`forward == true`) or previous (`forward == false`) violation in `rows`,
/// updating `selection` and `view` (T2.159, REQ_RUL_157).
///
/// Wraps around at the ends and reports wrapping in the returned [`Reply`].
pub fn step_violation(
    rows: &[ViolationRow],
    selection: &SelectionHandle,
    view: &ViewHandle,
    snapshot: &Snapshot,
    forward: bool,
) -> Reply {
    if rows.is_empty() {
        return Reply::text("no violations");
    }

    let sel = selection.items();
    let current = rows.iter().position(|r| sel.contains(&r.selection_id));
    let (next_idx, wrapped) = match (forward, current) {
        (true, Some(i)) if i + 1 < rows.len() => (i + 1, false),
        (true, Some(_)) => (0, true),
        (true, None) => (0, false),
        (false, Some(0)) => (rows.len() - 1, true),
        (false, Some(i)) => (i - 1, false),
        (false, None) => (rows.len() - 1, false),
    };

    let row = &rows[next_idx];
    let mut ids = BTreeSet::new();
    ids.insert(row.selection_id.clone());
    for uuid in &row.object_uuids {
        if !uuid.is_empty() {
            ids.insert(uuid.clone());
        }
    }
    selection.replace(ids);

    let vp = view.context().0;
    let viewport = if vp.width > 0.0 && vp.height > 0.0 {
        vp
    } else {
        ViewportSize::new(1280.0, 800.0)
    };
    if let Some(next_view) = frame_violation_view_default(&view.state(), &[row], snapshot, viewport) {
        view.set_state(next_view);
    }

    let suffix = if wrapped { " (wrapped)" } else { "" };
    Reply::text(format!(
        "violation {}/{}{suffix}: {} ({})",
        next_idx + 1,
        rows.len(),
        row.kind,
        row.rule
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_core::snapshot::Part;
    use ticad_model::board::{Board, Track, TrackGeom};

    fn sample_row(kind: &'static str, rule: &str, severity: Severity, waived: bool) -> ViolationRow {
        let key = ViolationKey {
            check: kind,
            item_uuids: vec!["u1".into()],
            layer: Some(LayerId::F_CU),
        };
        ViolationRow {
            selection_id: marker_selection_id(&key),
            key,
            kind: kind.to_owned(),
            rule: rule.to_owned(),
            severity,
            objects: vec!["track F.Cu".into()],
            object_uuids: vec!["u1".into()],
            location: Point::mm(10.0, 10.0),
            layer: Some(LayerId::F_CU),
            waived,
            bounds: vec![Rect::from_points(Point::mm(9.0, 9.0), Point::mm(11.0, 11.0))],
            required: Some(200_000),
            actual: Some(150_000),
        }
    }

    #[test]
    fn severity_filter_and_type_rule_grouping() {
        let rows = vec![
            sample_row("clearance", "Clearance", Severity::Error, false),
            sample_row("clearance", "HighVoltage", Severity::Warning, false),
            sample_row("silk_overlap", "Silk", Severity::Ignore, true),
        ];
        assert_eq!(
            group_key(&rows[0], ViolationGroupBy::TypeAndRule),
            "clearance — Clearance"
        );
        assert_eq!(
            group_key(&rows[1], ViolationGroupBy::TypeAndRule),
            "clearance — HighVoltage"
        );

        let only_errors = SeverityFilter {
            show_errors: true,
            show_warnings: false,
            show_ignored: false,
            show_waived: true,
        };
        let filtered = filter_violations(&rows, &only_errors, "");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].rule, "Clearance");

        let no_waived = SeverityFilter {
            show_errors: true,
            show_warnings: true,
            show_ignored: true,
            show_waived: false,
        };
        assert_eq!(filter_violations(&rows, &no_waived, "").len(), 2);
    }

    #[test]
    fn snapshot_violation_source_reads_attached_violations_and_frames() {
        let mut board = Board::new();
        let trk = Track {
            uuid: "trk-1".into(),
            net: board.intern_net("GND"),
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 10.0),
                b: Point::mm(20.0, 10.0),
            },
            locked: false,
        };
        board.tracks.push(trk);
        let v = Violation {
            kind: "track_width",
            rule: "MinWidth".into(),
            items: Vec::new(),
            item_uuids: vec!["trk-1".into()],
            pos: Point::mm(15.0, 10.0),
            layer: Some(LayerId::F_CU),
            required: Some(300_000),
            actual: Some(250_000),
            severity: Severity::Warning,
            state: ViolationState::Open,
        };
        let snap = Snapshot::new(1, Arc::new(board))
            .with_part(1, Part::Violations(Arc::new(vec![v])));

        let rows = SnapshotViolationSource.violations(&snap);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "track_width");
        assert_eq!(rows[0].rule, "MinWidth");
        assert_eq!(rows[0].severity, Severity::Warning);

        let mut editor = EditorState::new();
        assert!(select_violation_objects(&mut editor, &[&rows[0]]));
        assert!(editor.selection.contains("trk-1"));
        assert!(editor.selection.contains(&rows[0].selection_id));

        let view = ViewState::default();
        let framed = frame_violation_view_default(
            &view,
            &[&rows[0]],
            &snap,
            ViewportSize::new(1000.0, 800.0),
        )
        .expect("framed view");
        assert_ne!(view, framed);
    }

    #[test]
    fn step_violation_wraps_and_updates_selection() {
        let snap = Snapshot::new(1, Arc::new(Board::default()));
        let rows = vec![
            sample_row("clearance", "Clearance", Severity::Error, false),
            ViolationRow {
                selection_id: "marker:second".into(),
                object_uuids: vec!["u2".into()],
                ..sample_row("track_width", "MinWidth", Severity::Warning, false)
            },
        ];
        let sel = SelectionHandle::default();
        let view = ViewHandle::default();

        let r1 = step_violation(&rows, &sel, &view, &snap, true);
        assert!(r1.text.contains("1/2"));
        assert!(!r1.text.contains("wrapped"));
        assert!(sel.items().contains(&rows[0].selection_id));

        let r2 = step_violation(&rows, &sel, &view, &snap, true);
        assert!(r2.text.contains("2/2"));
        assert!(!r2.text.contains("wrapped"));
        assert!(sel.items().contains(&rows[1].selection_id));

        let r3 = step_violation(&rows, &sel, &view, &snap, true);
        assert!(r3.text.contains("1/2 (wrapped)"));
        assert!(sel.items().contains(&rows[0].selection_id));

        let r4 = step_violation(&rows, &sel, &view, &snap, false);
        assert!(r4.text.contains("2/2 (wrapped)"));
        assert!(sel.items().contains(&rows[1].selection_id));
    }
}
