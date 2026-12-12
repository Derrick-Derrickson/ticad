//! Snapper core and grid snapping (REQ_BRD_099, REQ_UI_062, ARCH_UI_007).
//!
//! [`Snapper::snap`] is the single decision function through which interactive tools resolve raw
//! pointer coordinates (or moved-object anchors). Registered [`SnapSource`]s are evaluated in a
//! fixed priority order (`Guide` > `ObjectHotspot` > `AlignmentGuide` > `Grid` > `None`) so later
//! sources plug in without changing any tool.

use crate::grid_types::{effective_grid, snap_point, GridObjectType, SnapContext as GridSnapContext};
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::tool::Modifiers;
use ticad_core::Snapshot;
use ticad_model::units::{Point, Rect};
use ticad_model::LayerId;

/// Preference key for the modifier combination that temporarily suspends grid snapping (`REQ_UI_062`).
pub const PREF_GRID_SUSPEND_MODIFIER: &str = "editor.snap_suspend_grid_modifier";

/// Preference key for enabling or disabling grid snapping globally.
pub const PREF_GRID_SNAP_ENABLED: &str = "editor.snap_grid_enabled";

/// Modifier combination that temporarily suspends grid snapping while held (`REQ_UI_062`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SuspendModifier {
    /// Alt key (default, matching KiCad).
    #[default]
    Alt,
    /// Ctrl key.
    Ctrl,
    /// Shift key.
    Shift,
    /// Ctrl+Shift chord (matching Altium).
    CtrlShift,
    /// Never suspend via modifier key.
    None,
}

impl SuspendModifier {
    /// Parse a preference string (`"alt"`, `"ctrl"`, `"shift"`, `"ctrl+shift"`, `"none"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "alt" => Ok(Self::Alt),
            "ctrl" | "control" => Ok(Self::Ctrl),
            "shift" => Ok(Self::Shift),
            "ctrl+shift" | "shift+ctrl" => Ok(Self::CtrlShift),
            "none" | "off" => Ok(Self::None),
            other => Err(format!(
                "unknown grid-snap suspend modifier '{other}' (expected alt, ctrl, shift, ctrl+shift, or none)"
            )),
        }
    }

    /// Canonical string identifier for preferences.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alt => "alt",
            Self::Ctrl => "ctrl",
            Self::Shift => "shift",
            Self::CtrlShift => "ctrl+shift",
            Self::None => "none",
        }
    }

    /// Whether the modifier combination is currently held in `mods`.
    pub fn is_held(self, mods: Modifiers) -> bool {
        match self {
            Self::Alt => mods.alt,
            Self::Ctrl => mods.ctrl,
            Self::Shift => mods.shift,
            Self::CtrlShift => mods.ctrl && mods.shift,
            Self::None => false,
        }
    }
}

/// Register snapping preferences into a preference [`PrefSchema`].
pub fn register_snap_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_GRID_SUSPEND_MODIFIER).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GRID_SUSPEND_MODIFIER,
                "Editor",
                "Suspend grid snap modifier",
                "Modifier key or chord held to temporarily disable grid snapping.",
                PrefValue::String(SuspendModifier::default().as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "alt".into(),
                "ctrl".into(),
                "shift".into(),
                "ctrl+shift".into(),
                "none".into(),
            ])),
        );
    }
    if schema.get(PREF_GRID_SNAP_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_GRID_SNAP_ENABLED,
            "Editor",
            "Enable grid snapping",
            "Snap cursor and moved objects to the active grid.",
            PrefValue::Bool(true),
        ));
    }
}

/// What kind of snap source produced a [`SnapResult`], ordered from highest priority to lowest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SnapKind {
    /// Explicit user guide line or named snap point.
    Guide,
    /// Object hotspot (pad centre, component origin, line/track end, midpoint, intersection).
    ObjectHotspot,
    /// Alignment guide to nearby component edges, centres, or pads.
    AlignmentGuide,
    /// Active board or regional grid (Cartesian or Polar).
    Grid,
    /// No snap source applied; the raw point was kept unchanged.
    #[default]
    None,
}

/// Visual guide segment emitted by a snap source for overlay rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapGuide {
    pub a: Point,
    pub b: Point,
    pub label: Option<String>,
}

/// Output of [`Snapper::snap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapResult {
    pub point: Point,
    pub kind: SnapKind,
    pub guides: Vec<SnapGuide>,
}

impl SnapResult {
    /// Unsnapped result keeping `point` as-is.
    pub fn none(point: Point) -> Self {
        Self {
            point,
            kind: SnapKind::None,
            guides: Vec::new(),
        }
    }

    /// Grid-snapped result at `point` with no guides.
    pub fn grid(point: Point) -> Self {
        Self {
            point,
            kind: SnapKind::Grid,
            guides: Vec::new(),
        }
    }
}

/// Context passed to [`Snapper::snap`] by the active tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapContext {
    /// Optional object category for per-object-type grid overrides (`REQ_BRD_069`).
    pub object_type: Option<GridObjectType>,
    /// Modifier keys held during the pointer event (`REQ_UI_062`).
    pub modifiers: Modifiers,
    /// Optional anchor of a moved object when snapping a move by its anchor (`REQ_BRD_099`).
    pub anchor: Option<Point>,
    /// Optional previous/reference point for segment-relative snap sources.
    pub reference_point: Option<Point>,
    /// Optional active board layer for layer-scoped snap sources (`REQ_UI_057`).
    pub active_layer: Option<LayerId>,
    /// Optional visible board rectangle for view-bounded snap sources (`REQ_UI_058`).
    pub view_rect: Option<Rect>,
    /// Optional index of the moved footprint in `Board::footprints` (`REQ_BRD_098`).
    pub moved_footprint: Option<usize>,
}

impl SnapContext {
    /// Context for cursor snapping with `modifiers`.
    pub const fn cursor(modifiers: Modifiers) -> Self {
        Self {
            object_type: None,
            modifiers,
            anchor: None,
            reference_point: None,
            active_layer: None,
            view_rect: None,
            moved_footprint: None,
        }
    }

    /// Context for a specific object category (with no modifiers held).
    pub const fn for_type(object_type: GridObjectType) -> Self {
        Self {
            object_type: Some(object_type),
            modifiers: Modifiers::NONE,
            anchor: None,
            reference_point: None,
            active_layer: None,
            view_rect: None,
            moved_footprint: None,
        }
    }

    /// Context for moving an object by its `anchor`.
    pub const fn for_move(
        object_type: Option<GridObjectType>,
        anchor: Point,
        modifiers: Modifiers,
    ) -> Self {
        Self {
            object_type,
            modifiers,
            anchor: Some(anchor),
            reference_point: None,
            active_layer: None,
            view_rect: None,
            moved_footprint: None,
        }
    }

    pub const fn with_object_type(mut self, object_type: GridObjectType) -> Self {
        self.object_type = Some(object_type);
        self
    }

    pub const fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    pub const fn with_anchor(mut self, anchor: Point) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub const fn with_reference_point(mut self, reference_point: Point) -> Self {
        self.reference_point = Some(reference_point);
        self
    }

    pub const fn with_active_layer(mut self, layer: LayerId) -> Self {
        self.active_layer = Some(layer);
        self
    }

    pub const fn with_view_rect(mut self, view_rect: Rect) -> Self {
        self.view_rect = Some(view_rect);
        self
    }

    pub const fn with_moved_footprint(mut self, footprint_index: usize) -> Self {
        self.moved_footprint = Some(footprint_index);
        self
    }

    /// Convert to the lower-level [`GridSnapContext`] used by board grid lookup.
    pub const fn grid_context(&self) -> GridSnapContext {
        GridSnapContext {
            object_type: self.object_type,
        }
    }
}

/// Pluggable snap source evaluated by [`Snapper::snap`] in fixed priority order.
pub trait SnapSource: Send + Sync {
    /// Priority kind of this source (ordered by [`SnapKind`]).
    fn kind(&self) -> SnapKind;

    /// Attempt to snap `raw` given `context` and `snapshot`.
    /// Return `Some(SnapResult)` to claim the point, or `None` to fall through.
    fn try_snap(
        &self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult>;
}

/// Built-in grid snap source (`REQ_BRD_099`, `REQ_UI_062`).
struct GridSnapSource {
    prefs: Option<PrefsHandle>,
    default_suspend: SuspendModifier,
}

impl GridSnapSource {
    fn is_enabled(&self) -> bool {
        self.prefs
            .as_ref()
            .and_then(|p| p.get(PREF_GRID_SNAP_ENABLED))
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    fn suspend_modifier(&self) -> SuspendModifier {
        self.prefs
            .as_ref()
            .and_then(|p| p.get(PREF_GRID_SUSPEND_MODIFIER))
            .and_then(|v| v.as_str().and_then(|s| SuspendModifier::parse(s).ok()))
            .unwrap_or(self.default_suspend)
    }
}

impl SnapSource for GridSnapSource {
    fn kind(&self) -> SnapKind {
        SnapKind::Grid
    }

    fn try_snap(
        &self,
        raw: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> Option<SnapResult> {
        if !self.is_enabled() || self.suspend_modifier().is_held(context.modifiers) {
            return None;
        }
        let grid_ctx = context.grid_context();
        effective_grid(&snapshot.board.grids, grid_ctx)?;
        let snapped = snap_point(&snapshot.board.grids, raw, grid_ctx);
        Some(SnapResult::grid(snapped))
    }
}

/// Central snapper evaluating registered [`SnapSource`]s in fixed priority order (`ARCH_UI_007`).
pub struct Snapper {
    sources: Vec<Box<dyn SnapSource>>,
}

impl Default for Snapper {
    fn default() -> Self {
        Self::new()
    }
}

impl Snapper {
    /// Create a snapper with the default grid source (`Alt` suspends grid snapping).
    pub fn new() -> Self {
        Self {
            sources: vec![Box::new(GridSnapSource {
                prefs: None,
                default_suspend: SuspendModifier::Alt,
            })],
        }
    }

    /// Create a snapper backed by user preferences [`PrefsHandle`].
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_snap_prefs);
        Self {
            sources: vec![Box::new(GridSnapSource {
                prefs: Some(prefs),
                default_suspend: SuspendModifier::Alt,
            })],
        }
    }

    /// Plug in an additional [`SnapSource`], maintaining fixed priority order by [`SnapKind`].
    pub fn add_source(&mut self, source: Box<dyn SnapSource>) {
        self.sources.push(source);
        self.sources.sort_by_key(|s| s.kind());
    }

    /// Snap `raw` against `snapshot` using `context`, evaluating sources in fixed priority order.
    pub fn snap(&self, raw: Point, context: &SnapContext, snapshot: &Snapshot) -> SnapResult {
        for source in &self.sources {
            if let Some(result) = source.try_snap(raw, context, snapshot) {
                return result;
            }
        }
        SnapResult::none(raw)
    }

    /// Snap a moved object by its `anchor` displaced by `raw_delta` (`REQ_BRD_099`).
    ///
    /// Computes the raw target anchor `anchor + raw_delta` and delegates to [`Snapper::snap`] so
    /// one function decides.
    pub fn snap_moved(
        &self,
        anchor: Point,
        raw_delta: Point,
        context: &SnapContext,
        snapshot: &Snapshot,
    ) -> SnapResult {
        let raw_anchor = Point::new(
            anchor.x.saturating_add(raw_delta.x),
            anchor.y.saturating_add(raw_delta.y),
        );
        let ctx = context.with_anchor(anchor);
        self.snap(raw_anchor, &ctx, snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_model::Board;

    struct StubHotspotSource(Option<Point>);

    impl SnapSource for StubHotspotSource {
        fn kind(&self) -> SnapKind {
            SnapKind::ObjectHotspot
        }

        fn try_snap(
            &self,
            _raw: Point,
            _context: &SnapContext,
            _snapshot: &Snapshot,
        ) -> Option<SnapResult> {
            self.0.map(|pt| SnapResult {
                point: pt,
                kind: SnapKind::ObjectHotspot,
                guides: vec![SnapGuide {
                    a: pt,
                    b: pt,
                    label: Some("pad".into()),
                }],
            })
        }
    }

    #[test]
    fn priority_order_prefers_higher_source_over_grid() {
        let snap = Snapshot::new(0, Arc::new(Board::new()));
        let mut snapper = Snapper::new();
        let hotspot = Point::new(1_234_567, 2_345_678);
        snapper.add_source(Box::new(StubHotspotSource(Some(hotspot))));

        let res = snapper.snap(
            Point::new(1_100_000, 2_100_000),
            &SnapContext::cursor(Modifiers::NONE),
            &snap,
        );
        assert_eq!(res.kind, SnapKind::ObjectHotspot);
        assert_eq!(res.point, hotspot);
        assert_eq!(res.guides.len(), 1);
    }

    #[test]
    fn falls_back_to_grid_when_higher_source_declines() {
        let snap = Snapshot::new(0, Arc::new(Board::new()));
        let mut snapper = Snapper::new();
        snapper.add_source(Box::new(StubHotspotSource(None)));

        let res = snapper.snap(
            Point::new(1_200_000, 2_800_000),
            &SnapContext::cursor(Modifiers::NONE),
            &snap,
        );
        assert_eq!(res.kind, SnapKind::Grid);
        assert_eq!(res.point, Point::new(1_000_000, 3_000_000));
    }

    #[test]
    fn no_active_grid_returns_none() {
        let mut board = Board::new();
        board.grids.grids.clear();
        let snap = Snapshot::new(0, Arc::new(board));
        let snapper = Snapper::new();

        let raw = Point::new(123_456, 654_321);
        let res = snapper.snap(raw, &SnapContext::cursor(Modifiers::NONE), &snap);
        assert_eq!(res, SnapResult::none(raw));
    }
}
