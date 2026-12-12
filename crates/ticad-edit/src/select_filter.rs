//! Persistent selection filter (`Filter`, `SelectFilterHandle`, `select.filter*` commands)
//! for REQ_UI_114, REQ_BRD_119, and REQ_UI_170 (ARCH_UI_008).

use crate::params::{ParamSpec, ParamType};
use crate::pick::{Filter, LockedFilter, SideFilter};
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use ticad_core::lock::is_locked;
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::via_layers;
use ticad_model::board::Board;
use ticad_model::layer::{LayerId, LayerSet};

/// Preference path controlling whether locked objects can be selected (REQ_UI_170).
pub const PREF_LOCKED_SELECTABLE: &str = "select.locked_selectable";

/// Preference path storing enabled object types for the persistent selection filter (REQ_UI_114).
pub const PREF_FILTER_TYPES: &str = "select.filter_types";

/// Preference path storing the active side filter (`"all"`, `"front"`, or `"back"`).
pub const PREF_FILTER_SIDE: &str = "select.filter_side";

/// Preference path storing the optional single-layer filter (empty string means any layer).
pub const PREF_FILTER_LAYER: &str = "select.filter_layer";

/// Preference path storing the locked-state filter (`"all"`, `"unlocked"`, or `"locked"`).
pub const PREF_FILTER_LOCKED: &str = "select.filter_locked";

/// Canonical list of all object type tokens accepted by `select.filter` and `select.filter_type`.
pub const ALL_FILTER_TYPES: &[&str] = &[
    "footprints",
    "tracks",
    "vias",
    "pads",
    "zones",
    "rule_areas",
    "text",
    "graphics",
    "dimensions",
    "points",
    "locked",
    "other",
];

fn default_type_list() -> Vec<String> {
    ALL_FILTER_TYPES.iter().map(|s| (*s).to_string()).collect()
}

/// Register the selection filter and locked-selectability preferences into `schema`.
pub fn register_select_filter_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_LOCKED_SELECTABLE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_LOCKED_SELECTABLE,
            "Selection",
            "Select locked objects",
            "Allow locked objects on the board to be selected.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_FILTER_TYPES).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_FILTER_TYPES,
            "Selection",
            "Selection filter object types",
            "Object types enabled in the persistent selection filter.",
            PrefValue::StringList(default_type_list()),
        ));
    }
    if schema.get(PREF_FILTER_SIDE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_FILTER_SIDE,
                "Selection",
                "Selection filter side",
                "Restrict selection to front, back, or all sides.",
                PrefValue::String(SideFilter::All.as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "all".into(),
                "front".into(),
                "back".into(),
            ])),
        );
    }
    if schema.get(PREF_FILTER_LAYER).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_FILTER_LAYER,
            "Selection",
            "Selection filter layer",
            "Optional single-layer restriction for selection (empty for all layers).",
            PrefValue::String(String::new()),
        ));
    }
    if schema.get(PREF_FILTER_LOCKED).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_FILTER_LOCKED,
                "Selection",
                "Selection filter locked state",
                "Restrict selection by locked state: all, unlocked, or locked.",
                PrefValue::String(LockedFilter::All.as_str().into()),
            )
            .with_type(PrefType::Enum(vec![
                "all".into(),
                "unlocked".into(),
                "locked".into(),
            ])),
        );
    }
}

#[derive(Default)]
struct SelectFilterState {
    filter: Filter,
    prefs: Option<PrefsHandle>,
}

/// Shared, thread-safe handle to the persistent selection [`Filter`] (ARCH_UI_008).
#[derive(Clone, Default)]
pub struct SelectFilterHandle(Arc<Mutex<SelectFilterState>>);

impl std::fmt::Debug for SelectFilterHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectFilterHandle")
            .field("filter", &self.get())
            .finish()
    }
}

impl SelectFilterHandle {
    /// Create a new handle with the default permissive filter and no preference store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a handle initialized to `filter` with no preference store.
    pub fn from_filter(filter: Filter) -> Self {
        Self(Arc::new(Mutex::new(SelectFilterState {
            filter,
            prefs: None,
        })))
    }

    /// Create a handle backed by `prefs`, registering the filter preferences and loading any
    /// persisted state.
    pub fn with_prefs(prefs: PrefsHandle) -> Self {
        let _ = prefs.register_schema(register_select_filter_prefs);
        let filter = read_filter_from_prefs(&prefs);
        Self(Arc::new(Mutex::new(SelectFilterState {
            filter,
            prefs: Some(prefs),
        })))
    }

    /// Attach a [`PrefsHandle`] to this handle, registering its schema and syncing state.
    pub fn attach_prefs(&self, prefs: PrefsHandle) {
        let _ = prefs.register_schema(register_select_filter_prefs);
        let loaded = read_filter_from_prefs(&prefs);
        let mut guard = self.0.lock().unwrap();
        guard.filter = loaded;
        guard.prefs = Some(prefs);
    }

    /// Return the current selection [`Filter`], reading any updates made through [`PrefsHandle`].
    pub fn get(&self) -> Filter {
        let mut guard = self.0.lock().unwrap();
        if let Some(prefs) = guard.prefs.clone() {
            guard.filter = read_filter_from_prefs(&prefs);
        }
        guard.filter.clone()
    }

    /// Replace the active [`Filter`] and persist it to [`PrefsHandle`] if attached.
    pub fn set(&self, filter: Filter) {
        let mut guard = self.0.lock().unwrap();
        guard.filter = filter.clone();
        if let Some(prefs) = &guard.prefs {
            write_filter_to_prefs(prefs, &filter);
        }
    }

    /// Mutate a clone of the active [`Filter`] and commit/persist it only if `f` returns `Ok`.
    pub fn try_update<R, E>(
        &self,
        f: impl FnOnce(&mut Filter) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut guard = self.0.lock().unwrap();
        if let Some(prefs) = guard.prefs.clone() {
            guard.filter = read_filter_from_prefs(&prefs);
        }
        let mut next = guard.filter.clone();
        let res = f(&mut next)?;
        guard.filter = next.clone();
        if let Some(prefs) = &guard.prefs {
            write_filter_to_prefs(prefs, &next);
        }
        Ok(res)
    }

    /// Mutate the active [`Filter`] and persist the result to [`PrefsHandle`] if attached.
    pub fn update<R>(&self, f: impl FnOnce(&mut Filter) -> R) -> R {
        self.try_update(|filter| Ok::<_, std::convert::Infallible>(f(filter)))
            .unwrap()
    }

    /// Reset the filter to allow all object types, sides, layers, and locked items.
    pub fn reset(&self) {
        self.set(Filter::all());
    }
}

fn read_filter_from_prefs(prefs: &PrefsHandle) -> Filter {
    let mut filter = Filter::all();

    if let Some(PrefValue::StringList(list)) = prefs.get(PREF_FILTER_TYPES) {
        let set: BTreeSet<String> = list.into_iter().map(|s| s.to_ascii_lowercase()).collect();
        filter.footprints = set.contains("footprints");
        filter.tracks = set.contains("tracks");
        filter.vias = set.contains("vias");
        filter.pads = set.contains("pads");
        filter.zones = set.contains("zones");
        filter.rule_areas = set.contains("rule_areas");
        filter.text = set.contains("text");
        filter.graphics = set.contains("graphics");
        filter.dimensions = set.contains("dimensions");
        filter.points = set.contains("points");
        filter.other = set.contains("other");
        filter.barcodes = filter.other;
        filter.include_locked = set.contains("locked");
    }

    if let Some(PrefValue::Bool(locked_sel)) = prefs.get(PREF_LOCKED_SELECTABLE) {
        filter.include_locked = locked_sel;
    }

    if let Some(PrefValue::String(side)) = prefs.get(PREF_FILTER_SIDE)
        && let Ok(parsed) = SideFilter::parse(&side)
    {
        filter.side = parsed;
    }

    if let Some(PrefValue::String(layer)) = prefs.get(PREF_FILTER_LAYER) {
        let trimmed = layer.trim();
        filter.layer = if trimmed.is_empty() {
            None
        } else {
            LayerId::from_name(trimmed)
        };
    }

    if let Some(PrefValue::String(locked)) = prefs.get(PREF_FILTER_LOCKED)
        && let Ok(parsed) = LockedFilter::parse(&locked)
    {
        filter.locked = parsed;
    }

    filter
}

fn write_filter_to_prefs(prefs: &PrefsHandle, filter: &Filter) {
    let mut types = Vec::new();
    if filter.footprints {
        types.push("footprints".to_string());
    }
    if filter.tracks {
        types.push("tracks".to_string());
    }
    if filter.vias {
        types.push("vias".to_string());
    }
    if filter.pads {
        types.push("pads".to_string());
    }
    if filter.zones {
        types.push("zones".to_string());
    }
    if filter.rule_areas {
        types.push("rule_areas".to_string());
    }
    if filter.text {
        types.push("text".to_string());
    }
    if filter.graphics {
        types.push("graphics".to_string());
    }
    if filter.dimensions {
        types.push("dimensions".to_string());
    }
    if filter.points {
        types.push("points".to_string());
    }
    if filter.include_locked {
        types.push("locked".to_string());
    }
    if filter.other {
        types.push("other".to_string());
    }
    let _ = prefs.set(PREF_FILTER_TYPES, PrefValue::StringList(types));
    let _ = prefs.set(PREF_LOCKED_SELECTABLE, PrefValue::Bool(filter.include_locked));
    let _ = prefs.set(
        PREF_FILTER_SIDE,
        PrefValue::String(filter.side.as_str().to_string()),
    );
    let _ = prefs.set(
        PREF_FILTER_LAYER,
        PrefValue::String(filter.layer.map(|l| l.name()).unwrap_or_default()),
    );
    let _ = prefs.set(
        PREF_FILTER_LOCKED,
        PrefValue::String(filter.locked.as_str().to_string()),
    );
}

fn set_all_types(filter: &mut Filter, enabled: bool) {
    filter.footprints = enabled;
    filter.tracks = enabled;
    filter.vias = enabled;
    filter.pads = enabled;
    filter.zones = enabled;
    filter.rule_areas = enabled;
    filter.text = enabled;
    filter.graphics = enabled;
    filter.dimensions = enabled;
    filter.points = enabled;
    filter.other = enabled;
    filter.barcodes = enabled;
    filter.include_locked = enabled;
}

fn set_type_flag(filter: &mut Filter, name: &str, enabled: Option<bool>) -> Result<bool, String> {
    let slot = match name.trim().to_ascii_lowercase().as_str() {
        "footprint" | "footprints" => &mut filter.footprints,
        "track" | "tracks" => &mut filter.tracks,
        "via" | "vias" => &mut filter.vias,
        "pad" | "pads" => &mut filter.pads,
        "zone" | "zones" => &mut filter.zones,
        "area" | "areas" | "rule_area" | "rule_areas" | "keepout" | "keepouts" => {
            &mut filter.rule_areas
        }
        "text" | "texts" => &mut filter.text,
        "graphic" | "graphics" => &mut filter.graphics,
        "dimension" | "dimensions" => &mut filter.dimensions,
        "point" | "points" => &mut filter.points,
        "locked" | "locked_items" => &mut filter.include_locked,
        "other" | "others" => {
            let next = enabled.unwrap_or(!filter.other);
            filter.other = next;
            filter.barcodes = next;
            return Ok(next);
        }
        other => {
            return Err(format!(
                "unknown filter type '{other}' (expected one of: {})",
                ALL_FILTER_TYPES.join(", ")
            ));
        }
    };
    let next = enabled.unwrap_or(!*slot);
    *slot = next;
    Ok(next)
}

pub(crate) fn apply_types_spec(filter: &mut Filter, spec: &str) -> Result<(), String> {
    let trimmed = spec.trim();
    if trimmed.eq_ignore_ascii_case("all") {
        set_all_types(filter, true);
        return Ok(());
    }
    if trimmed.eq_ignore_ascii_case("none") {
        set_all_types(filter, false);
        return Ok(());
    }
    let keep_locked = filter.include_locked;
    set_all_types(filter, false);
    filter.include_locked = keep_locked;
    for tok in trimmed.split([',', ' ']).filter(|s| !s.is_empty()) {
        set_type_flag(filter, tok, Some(true))?;
    }
    Ok(())
}

fn format_filter_summary(filter: &Filter) -> String {
    let mut enabled = Vec::new();
    if filter.footprints {
        enabled.push("footprints");
    }
    if filter.tracks {
        enabled.push("tracks");
    }
    if filter.vias {
        enabled.push("vias");
    }
    if filter.pads {
        enabled.push("pads");
    }
    if filter.zones {
        enabled.push("zones");
    }
    if filter.rule_areas {
        enabled.push("rule_areas");
    }
    if filter.text {
        enabled.push("text");
    }
    if filter.graphics {
        enabled.push("graphics");
    }
    if filter.dimensions {
        enabled.push("dimensions");
    }
    if filter.points {
        enabled.push("points");
    }
    if filter.include_locked {
        enabled.push("locked");
    }
    if filter.other {
        enabled.push("other");
    }
    let types_str = if enabled.is_empty() {
        "none".to_string()
    } else {
        enabled.join(",")
    };
    let layer_str = filter
        .layer
        .map(|l| l.name())
        .unwrap_or_else(|| "all".to_string());
    format!(
        "filter: types=[{types_str}] side={} layer={layer_str} locked={}",
        filter.side.as_str(),
        filter.locked.as_str()
    )
}

pub(crate) fn copper_stack(board: &Board) -> Vec<LayerId> {
    let mut stack: Vec<LayerId> = board
        .layers
        .iter()
        .filter(|l| l.id.is_copper())
        .map(|l| l.id)
        .collect();
    if stack.is_empty() {
        stack.push(LayerId::F_CU);
        stack.push(LayerId::B_CU);
    }
    stack
}

fn layer_set_matches_filter(layers: LayerSet, filter: &Filter) -> bool {
    filter.matches_layers(layers)
}

/// Return `true` if the object identified by `uuid` on `board` passes `filter`.
pub fn filter_allows_uuid(board: &Board, filter: &Filter, uuid: &str) -> bool {
    if !filter.matches_locked(is_locked(board, uuid)) {
        return false;
    }

    if let Some(i) = board.tracks.by_uuid(uuid)
        && let Some(t) = board.tracks.get(i)
    {
        return filter.tracks && filter.matches_layer(t.layer);
    }
    if let Some(i) = board.vias.by_uuid(uuid)
        && let Some(v) = board.vias.get(i)
    {
        let stack = copper_stack(board);
        return filter.vias && layer_set_matches_filter(via_layers(&stack, v), filter);
    }
    if let Some(i) = board.footprints.by_uuid(uuid)
        && let Some(f) = board.footprints.get(i)
    {
        return filter.footprints && filter.matches_layer(f.layer);
    }
    if let Some(i) = board.zones.by_uuid(uuid)
        && let Some(z) = board.zones.get(i)
    {
        let allowed = if z.keepout.is_some() {
            filter.rule_areas
        } else {
            filter.zones
        };
        return allowed && layer_set_matches_filter(z.layers, filter);
    }
    if board.areas.by_uuid(uuid).is_some() {
        if let Some(area) = board.areas().into_iter().find(|a| a.uuid == uuid) {
            return filter.rule_areas && layer_set_matches_filter(area.layers, filter);
        }
        return filter.rule_areas && filter.side == SideFilter::All && filter.layer.is_none();
    }
    if let Some(i) = board.texts.by_uuid(uuid)
        && let Some(t) = board.texts.get(i)
    {
        return filter.text && filter.matches_layer(t.layer);
    }
    if let Some(i) = board.graphics.by_uuid(uuid)
        && let Some(g) = board.graphics.get(i)
    {
        return filter.graphics && filter.matches_layer(g.layer);
    }
    if let Some(i) = board.dimensions.by_uuid(uuid)
        && let Some(d) = board.dimensions.get(i)
    {
        return filter.dimensions && filter.matches_layer(d.layer);
    }
    if let Some(i) = board.barcodes.by_uuid(uuid)
        && let Some(bc) = board.barcodes.get(i)
    {
        return filter.other && filter.barcodes && filter.matches_layer(bc.layer);
    }
    if let Some(i) = board.leaders.by_uuid(uuid)
        && let Some(l) = board.leaders.get(i)
    {
        return filter.other && filter.matches_layer(l.callout.layer);
    }
    if let Some(i) = board.tables.by_uuid(uuid)
        && let Some(t) = board.tables.get(i)
    {
        return filter.other && filter.matches_layer(t.layer);
    }
    if board.regions.by_uuid(uuid).is_some()
        || board.groups.by_uuid(uuid).is_some()
        || board.fab_notes.by_uuid(uuid).is_some()
        || board.variants.by_uuid(uuid).is_some()
        || board.stackups.by_uuid(uuid).is_some()
        || board.padstacks.by_uuid(uuid).is_some()
        || board.pad_shapes.by_uuid(uuid).is_some()
    {
        return filter.other;
    }

    for fp in &board.footprints {
        if let Some(p) = fp.pads.iter().find(|p| p.uuid == uuid) {
            return filter.pads && layer_set_matches_filter(p.layers, filter);
        }
        if let Some(g) = fp.graphics.iter().find(|g| g.uuid == uuid) {
            return filter.footprints && filter.matches_layer(g.layer);
        }
        if let Some(bc) = fp.barcodes.iter().find(|bc| bc.uuid == uuid) {
            return filter.footprints && filter.matches_layer(bc.layer);
        }
        if let Some(z) = fp.zones.iter().find(|z| z.uuid == uuid) {
            return filter.footprints && layer_set_matches_filter(z.layers, filter);
        }
    }

    filter.other
}

/// Filter `uuids` against `filter` on `board`, preserving order.
pub fn filter_uuids(board: &Board, filter: &Filter, uuids: Vec<String>) -> Vec<String> {
    uuids
        .into_iter()
        .filter(|id| filter_allows_uuid(board, filter, id))
        .collect()
}

fn filter_spec(id: &str, title: &str, desc: &str, keywords: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    let mut kw: Vec<String> = vec!["select".into(), "filter".into()];
    kw.extend(keywords.iter().map(|k| (*k).to_string()));
    s.keywords = kw;
    s.menu = Some("Edit/Select".into());
    s.example = Some(id.into());
    s.read_only = true;
    s
}

/// Register `select.filter`, `select.filter_reset`, `select.filter_type`, and
/// `select.locked_selectable`, plus their preference definitions.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_select_filter_prefs);

    let handle = r.select_filter();
    let mut spec = filter_spec(
        "select.filter",
        "Set selection filter",
        "Configure which object types, side, layer, and locked state can be selected.",
        &["types", "side", "layer", "locked"],
    );
    spec.params = vec![
        ParamSpec::optional("types", ParamType::Text, Value::Text(String::new()))
            .doc("Comma-separated enabled types, or 'all' or 'none'."),
        ParamSpec::optional("side", ParamType::Text, Value::Text(String::new()))
            .doc("Board side: all, front, or back."),
        ParamSpec::optional("layer", ParamType::Text, Value::Text(String::new()))
            .doc("Single layer name (e.g. F.Cu), or 'all' to clear."),
        ParamSpec::optional("locked", ParamType::Text, Value::Text(String::new()))
            .doc("Locked state filter: all, unlocked, or locked."),
    ];
    spec.example = Some("select.filter".into());
    r.register(
        spec,
        Box::new(move |_: &mut Engine, p| {
            let types_arg = p.str("types").unwrap_or_default().trim().to_string();
            let side_arg = p.str("side").unwrap_or_default().trim().to_string();
            let layer_arg = p.str("layer").unwrap_or_default().trim().to_string();
            let locked_arg = p.str("locked").unwrap_or_default().trim().to_string();

            let res: Result<Filter, String> = handle.try_update(|f| {
                if !types_arg.is_empty() {
                    apply_types_spec(f, &types_arg)?;
                }
                if !side_arg.is_empty() {
                    f.side = SideFilter::parse(&side_arg)?;
                }
                if !layer_arg.is_empty() {
                    if layer_arg.eq_ignore_ascii_case("all") || layer_arg.eq_ignore_ascii_case("none")
                    {
                        f.layer = None;
                    } else {
                        let id = LayerId::from_name(&layer_arg)
                            .ok_or_else(|| format!("unknown layer '{layer_arg}'"))?;
                        f.layer = Some(id);
                    }
                }
                if !locked_arg.is_empty() {
                    f.locked = LockedFilter::parse(&locked_arg)?;
                }
                Ok(f.clone())
            });

            match res {
                Ok(f) => Reply::text(format_filter_summary(&f)),
                Err(err) => Reply::error(format!("select.filter: {err}")),
            }
        }),
    )?;

    let handle = r.select_filter();
    r.register(
        filter_spec(
            "select.filter_reset",
            "Reset selection filter",
            "Reset the selection filter to allow all object types, sides, and layers.",
            &["reset", "clear", "all"],
        ),
        Box::new(move |_: &mut Engine, _| {
            handle.reset();
            Reply::text(format_filter_summary(&handle.get()))
        }),
    )?;

    let handle = r.select_filter();
    let mut type_spec = filter_spec(
        "select.filter_type",
        "Toggle selection filter type",
        "Enable, disable, or toggle one object type in the selection filter.",
        &["type", "toggle"],
    );
    type_spec.params = vec![
        ParamSpec::required("type", ParamType::Text).doc("Object type name."),
        ParamSpec::optional_keep("enabled", ParamType::Bool)
            .doc("True to enable, false to disable, or omit to toggle."),
    ];
    type_spec.example = Some("select.filter_type tracks true".into());
    r.register(
        type_spec,
        Box::new(move |_: &mut Engine, p| {
            let kind = p.str("type").unwrap_or_default();
            let enabled = p.get("enabled").and_then(|v| match v {
                Value::Bool(b) => Some(*b),
                _ => None,
            });
            let res = handle.try_update(|f| set_type_flag(f, kind, enabled));
            match res {
                Ok(state) => Reply::text(format!(
                    "filter type '{kind}' is now {}",
                    if state { "enabled" } else { "disabled" }
                )),
                Err(err) => Reply::error(format!("select.filter_type: {err}")),
            }
        }),
    )?;

    let handle = r.select_filter();
    let mut locked_spec = filter_spec(
        "select.locked_selectable",
        "Set locked object selectability",
        "Choose whether locked objects can be selected.",
        &["locked", "protect"],
    );
    locked_spec.params = vec![
        ParamSpec::optional_keep("enabled", ParamType::Bool)
            .doc("True to allow selecting locked objects, false to block, or omit to toggle."),
    ];
    locked_spec.example = Some("select.locked_selectable true".into());
    r.register(
        locked_spec,
        Box::new(move |_: &mut Engine, p| {
            let enabled = p.get("enabled").and_then(|v| match v {
                Value::Bool(b) => Some(*b),
                _ => None,
            });
            let next = handle.update(|f| {
                let val = enabled.unwrap_or(!f.include_locked);
                f.include_locked = val;
                val
            });
            Reply::text(format!(
                "locked objects selectable: {}",
                if next { "true" } else { "false" }
            ))
        }),
    )?;

    Ok(())
}
