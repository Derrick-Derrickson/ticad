//! Variant resolution and not-fitted component handling for fabrication outputs
//! (ARCH_OUT_001, ARCH_MODEL_005).
//!
//! Every component-data generator (placement, BOM, Gerber X3, IPC-2581, ODB++) calls
//! [`components_for_output`] so variant fitted states and field overrides are applied in one
//! place and no generator reads raw component fields.

use std::collections::BTreeMap;
use ticad_model::variant::Variant;
use ticad_model::Footprint;

use crate::framework::{Schema, SettingKind, Settings, Snapshot};

/// How not-fitted components are handled in component-data outputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotFittedMode {
    /// Leave not-fitted components out of the output.
    Omit,
    /// Keep not-fitted components in the output, carrying a not-fitted flag.
    #[default]
    Flag,
}

impl NotFittedMode {
    /// Parse the `not_fitted` setting (`"omit"` or `"flag"`), returning `None` when unset.
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, String> {
        match settings.get_str("not_fitted") {
            None => Ok(None),
            Some("omit") => Ok(Some(Self::Omit)),
            Some("flag") => Ok(Some(Self::Flag)),
            Some(other) => Err(format!(
                "invalid `not_fitted` value `{other}`: expected `omit` or `flag`"
            )),
        }
    }
}

/// Add the `variant` and `not_fitted` settings to a component-data generator's schema.
pub fn add_variant_settings(schema: Schema) -> Schema {
    schema
        .field(
            "variant",
            SettingKind::Text,
            "Assembly variant name (defaults to the board's active variant)",
        )
        .field(
            "not_fitted",
            SettingKind::Text,
            "How not-fitted components are handled: omit or flag",
        )
}

/// One component resolved for output under the selected assembly variant.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputComponent {
    /// Footprint with variant `fitted` (`attrs.dnp`) and field overrides applied.
    pub footprint: Footprint,
    /// Whether the component is fitted in the selected variant.
    pub fitted: bool,
    /// Component `exclude_from_bom` flag (independent of variant).
    pub exclude_from_bom: bool,
    /// Component `exclude_from_pos_files` flag (independent of variant).
    pub exclude_from_pos_files: bool,
    /// All resolved fields (including `Reference`, `Value`, and variant overrides).
    pub fields: BTreeMap<String, String>,
}

/// Resolve board components for output under `settings` (`variant` and `not_fitted`).
///
/// Applies variant fitted state (`attrs.dnp`) and field overrides (`Value` and user fields) so
/// generators never read raw component fields. When `not_fitted = "omit"`, components marked not
/// fitted in the selected variant are omitted; otherwise they are kept with `fitted = false` and
/// `footprint.attrs.dnp = true`.
pub fn components_for_output(
    snapshot: &Snapshot,
    settings: &Settings,
) -> Result<Vec<OutputComponent>, String> {
    components_for_board(&snapshot.board, settings)
}

pub(crate) fn components_for_board(
    board: &ticad_model::Board,
    settings: &Settings,
) -> Result<Vec<OutputComponent>, String> {
    let mode = NotFittedMode::from_settings(settings)?.unwrap_or_default();
    let variant: Option<&Variant> = match settings.get_str("variant") {
        Some(name) => {
            let v = board
                .variants
                .iter()
                .find(|v| v.name == name)
                .ok_or_else(|| format!("unknown variant `{name}`"))?;
            Some(v)
        }
        None => board.active_variant(),
    };

    let mut out = Vec::with_capacity(board.footprints.len());
    for f in board.footprints.iter() {
        let overlay = variant.and_then(|v| v.overlay.get(&f.uuid));
        let fitted = overlay.and_then(|o| o.fitted).unwrap_or(!f.has_attr("dnp"));
        if mode == NotFittedMode::Omit && !fitted {
            continue;
        }
        let mut fields: BTreeMap<String, String> = f
            .fields_for_save()
            .into_iter()
            .map(|x| (x.name, x.text))
            .collect();
        if let Some(o) = overlay {
            fields.extend(o.fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        }

        let mut footprint = f.clone();
        footprint.attrs.dnp = !fitted;
        if let Some(v) = fields.get("Value") {
            footprint.value = v.clone();
        }
        for (name, text) in fields
            .iter()
            .filter(|(n, _)| *n != "Value" && *n != "Reference")
        {
            match footprint.fields.iter_mut().find(|x| x.name == *name) {
                Some(x) => x.text = text.clone(),
                None => footprint
                    .fields
                    .push(ticad_model::footprint::Field::user(name, text)),
            }
        }

        out.push(OutputComponent {
            footprint,
            fitted,
            exclude_from_bom: f.attrs.exclude_from_bom,
            exclude_from_pos_files: f.attrs.exclude_from_pos_files,
            fields,
        });
    }
    Ok(out)
}
