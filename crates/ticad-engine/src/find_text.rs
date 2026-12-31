//! Text find and replace across footprint references, values, fields, and free
//! text (T2.434, REQ_UI_164, REQ_UI_165, ARCH_EDIT_004).

use std::collections::{BTreeMap, HashSet};
use ticad_core::{Op, Snapshot};
use ticad_model::board::Board;
use ticad_model::footprint::is_data_field;
use ticad_model::item::{Item, ItemKind};
use ticad_model::units::Point;

use crate::EngineError;

/// Scope for [`find_text`] and [`replace_all`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindScope {
    #[default]
    All,
    Refs,
    Values,
    Fields,
    Text,
}

impl FindScope {
    /// Parse a scope name (`""`/`"all"`, `"refs"`, `"values"`, `"fields"`, `"text"`).
    pub fn parse(s: &str) -> Result<Self, EngineError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "all" => Ok(Self::All),
            "refs" | "ref" | "references" => Ok(Self::Refs),
            "values" | "value" => Ok(Self::Values),
            "fields" | "field" => Ok(Self::Fields),
            "text" | "free" => Ok(Self::Text),
            other => Err(EngineError(format!(
                "find.text: unknown scope '{other}' (expected refs, values, fields, text, or all)"
            ))),
        }
    }

    /// Canonical lowercase name for this scope.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Refs => "refs",
            Self::Values => "values",
            Self::Fields => "fields",
            Self::Text => "text",
        }
    }
}

/// A single text match on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMatch {
    /// UUID of the matching footprint or free text item.
    pub item_uuid: String,
    /// Kind of item (`Footprint` or `Text`).
    pub item_kind: ItemKind,
    /// Human-readable item label (footprint reference or `"Text"`).
    pub item_label: String,
    /// Property name (`"Reference"`, `"Value"`, user field name, or `"Text"`).
    pub property: String,
    /// Full text of the matching property.
    pub text: String,
    /// Board position in nanometres (used for deterministic ordering and view centering).
    pub position: Point,
}

impl TextMatch {
    /// Format one match as a compact, human-readable line.
    pub fn format_line(&self) -> String {
        format!(
            "{} {} = {:?} @{}",
            self.item_label, self.property, self.text, self.position
        )
    }
}

/// Outcome of replacing one match or all matches.
#[derive(Clone, Debug)]
pub struct ReplaceOutcome {
    /// Replacement operations for one commit (empty if nothing changed).
    pub ops: Vec<Op>,
    /// Number of property matches replaced.
    pub replaced: usize,
    /// Number of board items modified.
    pub items_changed: usize,
}

impl ReplaceOutcome {
    /// Human-readable summary for command replies.
    pub fn summary(&self) -> String {
        format!(
            "replaced {} match(es) across {} item(s)",
            self.replaced, self.items_changed
        )
    }
}

fn property_rank(property: &str) -> u8 {
    match property {
        "Reference" => 0,
        "Value" => 1,
        "Text" => 2,
        _ => 3,
    }
}

/// Find all text matches for `pattern` in `scope`, ordered deterministically by
/// position (`x`, `y`), then item UUID, then property.
pub fn find_text(
    snap: &Snapshot,
    pattern: &str,
    scope: FindScope,
) -> Result<Vec<TextMatch>, EngineError> {
    if pattern.is_empty() {
        return Err(EngineError("find.text: pattern must not be empty".into()));
    }

    let b = &snap.board;
    let mut matches = Vec::new();
    let want_refs = matches!(scope, FindScope::All | FindScope::Refs);
    let want_values = matches!(scope, FindScope::All | FindScope::Values);
    let want_fields = matches!(scope, FindScope::All | FindScope::Fields);
    let want_text = matches!(scope, FindScope::All | FindScope::Text);

    if want_refs || want_values || want_fields {
        for fp in &b.footprints {
            if want_refs && fp.reference.contains(pattern) {
                matches.push(TextMatch {
                    item_uuid: fp.uuid.clone(),
                    item_kind: ItemKind::Footprint,
                    item_label: fp.reference.clone(),
                    property: "Reference".into(),
                    text: fp.reference.clone(),
                    position: fp.pos,
                });
            }
            if want_values && fp.value.contains(pattern) {
                matches.push(TextMatch {
                    item_uuid: fp.uuid.clone(),
                    item_kind: ItemKind::Footprint,
                    item_label: fp.reference.clone(),
                    property: "Value".into(),
                    text: fp.value.clone(),
                    position: fp.pos,
                });
            }
            if want_fields {
                for field in &fp.fields {
                    // ticad's own data is not text to be found or replaced.
                    if !field.is_fixed() && !is_data_field(&field.name) && field.text.contains(pattern) {
                        matches.push(TextMatch {
                            item_uuid: fp.uuid.clone(),
                            item_kind: ItemKind::Footprint,
                            item_label: fp.reference.clone(),
                            property: field.name.clone(),
                            text: field.text.clone(),
                            position: fp.pos,
                        });
                    }
                }
            }
        }
    }

    if want_text {
        for txt in &b.texts {
            if txt.text.contains(pattern) {
                matches.push(TextMatch {
                    item_uuid: txt.uuid.clone(),
                    item_kind: ItemKind::Text,
                    item_label: "Text".into(),
                    property: "Text".into(),
                    text: txt.text.clone(),
                    position: txt.at,
                });
            }
        }
    }

    matches.sort_by(|a, b| {
        (
            a.position.x,
            a.position.y,
            &a.item_uuid,
            property_rank(&a.property),
            &a.property,
        )
            .cmp(&(
                b.position.x,
                b.position.y,
                &b.item_uuid,
                property_rank(&b.property),
                &b.property,
            ))
    });

    Ok(matches)
}

fn check_unique_reference(b: &Board, uuid: &str, new_ref: &str) -> Result<(), EngineError> {
    if new_ref.is_empty() {
        return Err(EngineError(
            "find.replace: reference designator must not be empty".into(),
        ));
    }
    if b.footprints
        .iter()
        .any(|fp| fp.uuid != uuid && fp.reference == new_ref)
    {
        return Err(EngineError(format!(
            "find.replace: replacement would duplicate reference designator '{new_ref}'"
        )));
    }
    Ok(())
}

/// Plan a replacement for a single [`TextMatch`], refusing any replacement that
/// would leave an empty or duplicate reference designator.
pub fn replace_match(
    snap: &Snapshot,
    target: &TextMatch,
    pattern: &str,
    replacement: &str,
) -> Result<ReplaceOutcome, EngineError> {
    if pattern.is_empty() {
        return Err(EngineError(
            "find.replace: pattern must not be empty".into(),
        ));
    }
    let b = &snap.board;
    match target.item_kind {
        ItemKind::Footprint => {
            let id = b.footprints.by_uuid(&target.item_uuid).ok_or_else(|| {
                EngineError(format!(
                    "find.replace: footprint '{}' no longer exists",
                    target.item_label
                ))
            })?;
            let mut fp = b.footprints[id].clone();
            let changed = apply_footprint_replace(b, &mut fp, &target.property, pattern, replacement)?;
            if !changed {
                return Ok(ReplaceOutcome {
                    ops: Vec::new(),
                    replaced: 0,
                    items_changed: 0,
                });
            }
            Ok(ReplaceOutcome {
                ops: vec![Op::Replace(Item::Footprint(fp))],
                replaced: 1,
                items_changed: 1,
            })
        }
        ItemKind::Text => {
            let id = b.texts.by_uuid(&target.item_uuid).ok_or_else(|| {
                EngineError("find.replace: text item no longer exists".into())
            })?;
            let mut txt = b.texts[id].clone();
            let new_text = txt.text.replace(pattern, replacement);
            if new_text == txt.text {
                return Ok(ReplaceOutcome {
                    ops: Vec::new(),
                    replaced: 0,
                    items_changed: 0,
                });
            }
            txt.text = new_text;
            Ok(ReplaceOutcome {
                ops: vec![Op::Replace(Item::Text(txt))],
                replaced: 1,
                items_changed: 1,
            })
        }
        other => Err(EngineError(format!(
            "find.replace: unsupported item kind '{}'",
            other.name()
        ))),
    }
}

fn apply_footprint_replace(
    b: &Board,
    fp: &mut ticad_model::footprint::Footprint,
    property: &str,
    pattern: &str,
    replacement: &str,
) -> Result<bool, EngineError> {
    match property {
        "Reference" => {
            let new_ref = fp.reference.replace(pattern, replacement);
            if new_ref == fp.reference {
                return Ok(false);
            }
            check_unique_reference(b, &fp.uuid, &new_ref)?;
            fp.reference = new_ref.clone();
            if let Some(f) = fp.field_mut("Reference") {
                f.text = new_ref;
            }
            Ok(true)
        }
        "Value" => {
            let new_val = fp.value.replace(pattern, replacement);
            if new_val == fp.value {
                return Ok(false);
            }
            fp.value = new_val.clone();
            if let Some(f) = fp.field_mut("Value") {
                f.text = new_val;
            }
            Ok(true)
        }
        name if is_data_field(name) => Ok(false),
        field_name => {
            let Some(f) = fp.field_mut(field_name) else {
                return Ok(false);
            };
            let new_text = f.text.replace(pattern, replacement);
            if new_text == f.text {
                return Ok(false);
            }
            f.text = new_text;
            Ok(true)
        }
    }
}

/// Plan replacements for all matches of `pattern` in `scope` as one commit.
/// Refuses the entire batch if any footprint reference would become empty or
/// collide with another footprint's reference.
pub fn replace_all(
    snap: &Snapshot,
    pattern: &str,
    scope: FindScope,
    replacement: &str,
) -> Result<ReplaceOutcome, EngineError> {
    let matches = find_text(snap, pattern, scope)?;
    if matches.is_empty() {
        return Ok(ReplaceOutcome {
            ops: Vec::new(),
            replaced: 0,
            items_changed: 0,
        });
    }

    let b = &snap.board;
    let mut by_item: BTreeMap<(u8, String), Vec<TextMatch>> = BTreeMap::new();
    for m in matches {
        let kind_key = match m.item_kind {
            ItemKind::Footprint => 0,
            ItemKind::Text => 1,
            _ => 2,
        };
        by_item
            .entry((kind_key, m.item_uuid.clone()))
            .or_default()
            .push(m);
    }

    let mut ops = Vec::new();
    let mut replaced = 0usize;
    let mut items_changed = 0usize;
    let mut updated_refs: BTreeMap<String, String> = BTreeMap::new();

    for ((kind_key, uuid), item_matches) in by_item {
        match kind_key {
            0 => {
                let Some(id) = b.footprints.by_uuid(&uuid) else {
                    continue;
                };
                let mut fp = b.footprints[id].clone();
                let mut fp_changed = false;
                for m in &item_matches {
                    match m.property.as_str() {
                        "Reference" => {
                            let new_ref = fp.reference.replace(pattern, replacement);
                            if new_ref.is_empty() {
                                return Err(EngineError(
                                    "find.replace_all: reference designator must not be empty"
                                        .into(),
                                ));
                            }
                            if new_ref != fp.reference {
                                fp.reference = new_ref.clone();
                                if let Some(f) = fp.field_mut("Reference") {
                                    f.text = new_ref.clone();
                                }
                                updated_refs.insert(fp.uuid.clone(), new_ref);
                                fp_changed = true;
                                replaced += 1;
                            }
                        }
                        "Value" => {
                            let new_val = fp.value.replace(pattern, replacement);
                            if new_val != fp.value {
                                fp.value = new_val.clone();
                                if let Some(f) = fp.field_mut("Value") {
                                    f.text = new_val;
                                }
                                fp_changed = true;
                                replaced += 1;
                            }
                        }
                        field_name => {
                            if let Some(f) = fp.field_mut(field_name) {
                                let new_text = f.text.replace(pattern, replacement);
                                if new_text != f.text {
                                    f.text = new_text;
                                    fp_changed = true;
                                    replaced += 1;
                                }
                            }
                        }
                    }
                }
                if fp_changed {
                    items_changed += 1;
                    ops.push(Op::Replace(Item::Footprint(fp)));
                }
            }
            1 => {
                let Some(id) = b.texts.by_uuid(&uuid) else {
                    continue;
                };
                let mut txt = b.texts[id].clone();
                let new_text = txt.text.replace(pattern, replacement);
                if new_text != txt.text {
                    txt.text = new_text;
                    items_changed += 1;
                    replaced += 1;
                    ops.push(Op::Replace(Item::Text(txt)));
                }
            }
            _ => {}
        }
    }

    if !updated_refs.is_empty() {
        let mut seen_updated: HashSet<&str> = HashSet::with_capacity(updated_refs.len());
        for new_ref in updated_refs.values() {
            if !seen_updated.insert(new_ref.as_str()) {
                return Err(EngineError(format!(
                    "find.replace_all: replacement would duplicate reference designator '{new_ref}'"
                )));
            }
        }
        for fp in &b.footprints {
            if !updated_refs.contains_key(&fp.uuid) && seen_updated.contains(fp.reference.as_str()) {
                return Err(EngineError(format!(
                    "find.replace_all: replacement would duplicate reference designator '{}'",
                    fp.reference
                )));
            }
        }
    }

    Ok(ReplaceOutcome {
        ops,
        replaced,
        items_changed,
    })
}
