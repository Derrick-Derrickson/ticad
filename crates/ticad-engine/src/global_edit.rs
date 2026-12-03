//! Global edit of tracks, vias, text and graphics by scope
//! (`edit.global`, T2.433, REQ_UI_159, REQ_UI_160, REQ_RTE_088, ARCH_EDIT_004).

use std::collections::HashSet;
use ticad_core::lock::is_locked;
use ticad_core::{Op, Snapshot};
use ticad_geom::prim::Prim;
use ticad_geom::ItemRef;
use ticad_model::annot::TextItem;
use ticad_model::board::{Board, Graphic, NetId, Track, TrackGeom, Via};
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::reflect::{Reflect, Value};
use ticad_model::stack::StackKind;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::bulk_edit::eval_item_value;
use crate::EngineError;

/// Item family targeted by `edit.global`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalKind {
    Tracks,
    Vias,
    Text,
    Graphics,
}

impl GlobalKind {
    /// Parse a kind keyword (`tracks`, `vias`, `text`, `graphics` or singular forms).
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "track" | "tracks" => Ok(Self::Tracks),
            "via" | "vias" => Ok(Self::Vias),
            "text" | "texts" => Ok(Self::Text),
            "graphic" | "graphics" => Ok(Self::Graphics),
            other => Err(EngineError(format!(
                "edit.global: unknown kind '{other}' (expected tracks, vias, text or graphics)"
            ))),
        }
    }

    /// Plural display name used in replies and diagnostics.
    pub fn plural_name(self) -> &'static str {
        match self {
            Self::Tracks => "tracks",
            Self::Vias => "vias",
            Self::Text => "text items",
            Self::Graphics => "graphics",
        }
    }
}

/// Scope filter for `edit.global`: every populated clause is combined with logical AND.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalScope {
    pub net: Option<String>,
    pub net_class: Option<String>,
    pub layer: Option<String>,
    pub selection: bool,
}

impl GlobalScope {
    /// Parse a scope string such as `all`, `selection`, `net=GND layer=F.Cu`, or
    /// `netclass=Power selection`. Clauses may be separated by whitespace, `,`, `;`, or `and`.
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        let tokens = split_scope_tokens(raw)?;
        if tokens.is_empty() {
            return Err(EngineError(
                "edit.global: scope must not be empty (use 'all', 'selection', or filters like 'net=GND layer=F.Cu')".into(),
            ));
        }

        let mut scope = Self::default();
        for tok in tokens {
            let lower = tok.to_ascii_lowercase();
            if lower == "and" {
                continue;
            }
            if lower == "all" || tok == "*" {
                continue;
            }
            if lower == "selection" || lower == "selected" {
                scope.selection = true;
                continue;
            }
            let Some((key, val)) = tok.split_once('=').or_else(|| tok.split_once(':')) else {
                return Err(EngineError(format!(
                    "edit.global: invalid scope clause '{tok}' (expected all, selection, net=..., netclass=..., or layer=...)"
                )));
            };
            let val = strip_quotes(val.trim());
            if val.is_empty() {
                return Err(EngineError(format!(
                    "edit.global: empty value for scope filter '{key}'"
                )));
            }
            match key.trim().to_ascii_lowercase().as_str() {
                "net" => scope.net = Some(val.to_owned()),
                "netclass" | "net_class" | "class" => scope.net_class = Some(val.to_owned()),
                "layer" => scope.layer = Some(val.to_owned()),
                other => {
                    return Err(EngineError(format!(
                        "edit.global: unknown scope filter '{other}' (expected net, netclass, layer, or selection)"
                    )));
                }
            }
        }
        Ok(scope)
    }
}

fn strip_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// Split scope text into clauses, respecting single/double quotes for values with spaces.
fn split_scope_tokens(raw: &str) -> Result<Vec<String>, EngineError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                cur.push(ch);
                quote = None;
            }
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                cur.push(ch);
                quote = Some(ch);
            }
            None if ch.is_whitespace() || ch == ',' || ch == ';' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if quote.is_some() {
        return Err(EngineError("edit.global: unterminated quote in scope".into()));
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Result of planning a global edit across a scope.
#[derive(Clone, Debug)]
pub struct GlobalEditOutcome {
    /// Replacement operations for one atomic commit (empty if nothing changed).
    pub ops: Vec<Op>,
    /// Target item kind.
    pub kind: GlobalKind,
    /// Canonical property name that was edited.
    pub property: String,
    /// Number of items matching the scope.
    pub matched: usize,
    /// Number of items whose property actually changed.
    pub changed: usize,
    /// Number of matched items skipped because they are locked.
    pub locked: usize,
}

impl GlobalEditOutcome {
    /// Human-readable summary for command replies.
    pub fn summary(&self) -> String {
        if self.locked > 0 {
            format!(
                "matched {} {}, changed {} ({}, skipped {} locked)",
                self.matched,
                self.kind.plural_name(),
                self.changed,
                self.property,
                self.locked
            )
        } else {
            format!(
                "matched {} {}, changed {} ({})",
                self.matched,
                self.kind.plural_name(),
                self.changed,
                self.property
            )
        }
    }
}

struct ResolvedScope<'a> {
    net: Option<NetId>,
    net_class: Option<&'a str>,
    layer: Option<LayerId>,
    selection: Option<HashSet<&'a str>>,
}

fn resolve_scope<'a>(
    b: &'a Board,
    kind: GlobalKind,
    scope: &'a GlobalScope,
    selection: &'a [String],
) -> Result<ResolvedScope<'a>, EngineError> {
    let net = match &scope.net {
        Some(name) => {
            if kind == GlobalKind::Text {
                return Err(EngineError(
                    "edit.global: text items cannot be filtered by net".into(),
                ));
            }
            let id = *b
                .net_index
                .get(name.as_str())
                .ok_or_else(|| EngineError(format!("edit.global: no net '{name}'")))?;
            Some(id)
        }
        None => None,
    };

    let net_class = match &scope.net_class {
        Some(name) => {
            if kind == GlobalKind::Text {
                return Err(EngineError(
                    "edit.global: text items cannot be filtered by net class".into(),
                ));
            }
            if !b.rules.netclasses().iter().any(|c| c.name == *name) {
                return Err(EngineError(format!(
                    "edit.global: no net class '{name}'"
                )));
            }
            Some(name.as_str())
        }
        None => None,
    };

    let layer = match &scope.layer {
        Some(name) => Some(crate::resolve_layer(b, name)?),
        None => None,
    };

    let sel_set = if scope.selection {
        Some(selection.iter().map(String::as_str).collect())
    } else {
        None
    };

    Ok(ResolvedScope {
        net,
        net_class,
        layer,
        selection: sel_set,
    })
}

fn resolve_property<T: Reflect>(kind: GlobalKind, raw_name: &str) -> Result<&'static str, EngineError> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err(EngineError("edit.global: property name must not be empty".into()));
    }
    let mapped = match (kind, trimmed.to_ascii_lowercase().as_str()) {
        (GlobalKind::Vias, "size" | "via_size") => "Diameter",
        (GlobalKind::Vias, "via_drill") => "Drill",
        _ => trimmed,
    };
    let prop = T::property(mapped).or_else(|| {
        T::properties()
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(mapped))
    });
    let Some(prop) = prop else {
        return Err(EngineError(format!(
            "edit.global: {} has no property '{trimmed}'",
            kind.plural_name()
        )));
    };
    if prop.name == "UUID" || prop.set.is_none() {
        return Err(EngineError(format!(
            "edit.global: {} is read-only",
            prop.name
        )));
    }
    Ok(prop.name)
}

fn matches_net_and_class(b: &Board, item_net: NetId, scope: &ResolvedScope<'_>) -> bool {
    if let Some(want) = scope.net
        && item_net != want
    {
        return false;
    }
    if let Some(want_class) = scope.net_class {
        let Some(eff) = b.net_params(item_net) else {
            return false;
        };
        if eff.name != want_class {
            return false;
        }
    }
    true
}

fn matches_selection(uuid: &str, scope: &ResolvedScope<'_>) -> bool {
    scope
        .selection
        .as_ref()
        .is_none_or(|set| set.contains(uuid))
}

fn via_on_layer(b: &Board, v: &Via, layer: LayerId) -> bool {
    let pos = |id: LayerId| {
        b.stack
            .layers
            .iter()
            .filter(|l| l.kind == StackKind::Copper)
            .position(|l| b.layer_by_name(&l.name) == Some(id))
    };
    match (pos(v.layers.0), pos(v.layers.1), pos(layer)) {
        (Some(a), Some(c), Some(x)) => (a.min(c)..=a.max(c)).contains(&x),
        _ => v.layers.0 == layer || v.layers.1 == layer,
    }
}

fn track_prims(t: &Track) -> Vec<Prim> {
    match t.geom {
        TrackGeom::Segment { a, b } => vec![Prim::cap(a, b, t.width / 2)],
        TrackGeom::Arc { start, mid, end } => vec![Prim::arc(start, mid, end, t.width / 2)],
    }
}

fn rule_value_for_track(
    b: &Board,
    res: &Resolver,
    idx: usize,
    t: &Track,
    prop_name: &str,
) -> Result<Value, EngineError> {
    if prop_name != "Width" {
        return Err(EngineError(format!(
            "edit.global: 'rule' is only supported for Track Width (got '{prop_name}')"
        )));
    }
    let prims = track_prims(t);
    let subj = Subject {
        item: ItemRef::Track(idx as u32),
        net: t.net,
        prims: &prims,
    };
    let mom = res.value(b, &RuleKind::TrackWidth, subj, Some(t.layer));
    let w = mom
        .opt
        .or(mom.min)
        .or(mom.max)
        .unwrap_or_else(|| b.net_track_width(t.net));
    Ok(Value::Length(w))
}

fn rule_value_for_via(
    b: &Board,
    res: &Resolver,
    idx: usize,
    v: &Via,
    prop_name: &str,
) -> Result<Value, EngineError> {
    let rule_kind = match prop_name {
        "Diameter" => RuleKind::ViaDiameter,
        "Drill" => RuleKind::HoleSize,
        _ => {
            return Err(EngineError(format!(
                "edit.global: 'rule' is only supported for Via Diameter or Drill (got '{prop_name}')"
            )));
        }
    };
    let prims = [Prim::cap(v.pos, v.pos, v.size / 2)];
    let subj = Subject {
        item: ItemRef::Via(idx as u32),
        net: v.net,
        prims: &prims,
    };
    let mom = res.value(b, &rule_kind, subj, None);
    let fallback = match prop_name {
        "Diameter" => b.rules.via_size,
        _ => b.rules.via_drill,
    };
    let val = mom.opt.or(mom.min).or(mom.max).unwrap_or(fallback);
    Ok(Value::Length(val))
}

#[derive(Default)]
struct EditState {
    ops: Vec<Op>,
    matched: usize,
    changed: usize,
    locked: usize,
}

fn apply_edit<T: Reflect + Clone>(
    b: &Board,
    item: &T,
    uuid: &str,
    prop_name: &str,
    new_val: Result<Value, EngineError>,
    wrap: fn(T) -> Item,
    state: &mut EditState,
) -> Result<(), EngineError> {
    state.matched += 1;
    if is_locked(b, uuid) {
        state.locked += 1;
        return Ok(());
    }
    let cur = item
        .get(prop_name)
        .map_err(|e| EngineError(format!("edit.global: {e}")))?;
    let next = new_val?;
    if next == cur {
        return Ok(());
    }
    let mut updated = item.clone();
    updated
        .set(prop_name, next)
        .map_err(|e| EngineError(format!("edit.global: {e}")))?;
    state.ops.push(Op::Replace(wrap(updated)));
    state.changed += 1;
    Ok(())
}

/// Edit all items of `kind` matching `scope`, returning ops for one atomic commit.
///
/// Locked items in the scope are skipped and counted. If `raw_value` is `rule` (for track
/// `Width` or via `Diameter`/`Drill`), each item takes its resolved net-class / custom-rule value.
pub fn global_edit(
    snapshot: &Snapshot,
    kind: GlobalKind,
    scope: &GlobalScope,
    selection: &[String],
    name: &str,
    raw_value: &str,
    default_unit: LengthUnit,
) -> Result<GlobalEditOutcome, EngineError> {
    let b = &snapshot.board;
    let resolved = resolve_scope(b, kind, scope, selection)?;
    let use_rule = raw_value.trim().eq_ignore_ascii_case("rule");

    let prop_name = match kind {
        GlobalKind::Tracks => resolve_property::<Track>(kind, name)?,
        GlobalKind::Vias => resolve_property::<Via>(kind, name)?,
        GlobalKind::Text => resolve_property::<TextItem>(kind, name)?,
        GlobalKind::Graphics => resolve_property::<Graphic>(kind, name)?,
    };

    if use_rule {
        match (kind, prop_name) {
            (GlobalKind::Tracks, "Width")
            | (GlobalKind::Vias, "Diameter")
            | (GlobalKind::Vias, "Drill") => {}
            (GlobalKind::Tracks | GlobalKind::Vias, _) => {
                return Err(EngineError(format!(
                    "edit.global: 'rule' is only supported for Track Width and Via Diameter/Drill (got '{prop_name}')"
                )));
            }
            (GlobalKind::Text | GlobalKind::Graphics, _) => {
                return Err(EngineError(
                    "edit.global: 'rule' is only supported for tracks and vias".into(),
                ));
            }
        }
    }

    let resolver = use_rule.then(|| Resolver::new(b));
    let mut state = EditState::default();

    match kind {
        GlobalKind::Tracks => {
            for (idx, t) in b.tracks.iter().enumerate() {
                if !matches_selection(&t.uuid, &resolved)
                    || !matches_net_and_class(b, t.net, &resolved)
                    || resolved.layer.is_some_and(|l| t.layer != l)
                {
                    continue;
                }
                let next = if let Some(res) = resolver.as_ref() {
                    rule_value_for_track(b, res, idx, t, prop_name)
                } else {
                    let cur = t
                        .get(prop_name)
                        .map_err(|e| EngineError(format!("edit.global: {e}")))?;
                    eval_item_value(b, prop_name, &cur, raw_value, default_unit)
                        .map_err(|e| EngineError(format!("edit.global: {prop_name}: {e}")))
                };
                apply_edit(
                    b,
                    t,
                    &t.uuid,
                    prop_name,
                    next,
                    Item::Track,
                    &mut state,
                )?;
            }
        }
        GlobalKind::Vias => {
            for (idx, v) in b.vias.iter().enumerate() {
                if !matches_selection(&v.uuid, &resolved)
                    || !matches_net_and_class(b, v.net, &resolved)
                    || resolved.layer.is_some_and(|l| !via_on_layer(b, v, l))
                {
                    continue;
                }
                let next = if let Some(res) = resolver.as_ref() {
                    rule_value_for_via(b, res, idx, v, prop_name)
                } else {
                    let cur = v
                        .get(prop_name)
                        .map_err(|e| EngineError(format!("edit.global: {e}")))?;
                    eval_item_value(b, prop_name, &cur, raw_value, default_unit)
                        .map_err(|e| EngineError(format!("edit.global: {prop_name}: {e}")))
                };
                apply_edit(
                    b,
                    v,
                    &v.uuid,
                    prop_name,
                    next,
                    Item::Via,
                    &mut state,
                )?;
            }
        }
        GlobalKind::Text => {
            for tx in b.texts.iter() {
                if !matches_selection(&tx.uuid, &resolved)
                    || resolved.layer.is_some_and(|l| tx.layer != l)
                {
                    continue;
                }
                let cur = tx
                    .get(prop_name)
                    .map_err(|e| EngineError(format!("edit.global: {e}")))?;
                let next = eval_item_value(b, prop_name, &cur, raw_value, default_unit)
                    .map_err(|e| EngineError(format!("edit.global: {prop_name}: {e}")));
                apply_edit(
                    b,
                    tx,
                    &tx.uuid,
                    prop_name,
                    next,
                    Item::Text,
                    &mut state,
                )?;
            }
        }
        GlobalKind::Graphics => {
            for g in b.graphics.iter() {
                if !matches_selection(&g.uuid, &resolved)
                    || !matches_net_and_class(b, g.net, &resolved)
                    || resolved.layer.is_some_and(|l| g.layer != l)
                {
                    continue;
                }
                let cur = g
                    .get(prop_name)
                    .map_err(|e| EngineError(format!("edit.global: {e}")))?;
                let next = eval_item_value(b, prop_name, &cur, raw_value, default_unit)
                    .map_err(|e| EngineError(format!("edit.global: {prop_name}: {e}")));
                apply_edit(
                    b,
                    g,
                    &g.uuid,
                    prop_name,
                    next,
                    Item::Graphic,
                    &mut state,
                )?;
            }
        }
    }

    Ok(GlobalEditOutcome {
        ops: state.ops,
        kind,
        property: prop_name.to_owned(),
        matched: state.matched,
        changed: state.changed,
        locked: state.locked,
    })
}
