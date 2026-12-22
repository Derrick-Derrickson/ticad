//! Geographic reference designator re-annotation (T3.024, REQ_BRD_135, ARCH_PLACE_002).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use ticad_core::lock::is_locked;
use ticad_core::{Op, Snapshot};
use ticad_model::board::GraphicGeom;
use ticad_model::footprint::Footprint;
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::units::Nm;

use crate::EngineError;

/// Sweep direction for geographic re-annotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReannotateDirection {
    /// Top-to-bottom rows, left-to-right within each row.
    #[default]
    LtrTtb,
    /// Top-to-bottom rows, right-to-left within each row.
    RtlTtb,
    /// Bottom-to-top rows, left-to-right within each row.
    LtrBtt,
    /// Bottom-to-top rows, right-to-left within each row.
    RtlBtt,
    /// Left-to-right columns, top-to-bottom within each column.
    TtbLtr,
    /// Left-to-right columns, bottom-to-top within each column.
    BttLtr,
    /// Right-to-left columns, top-to-bottom within each column.
    TtbRtl,
    /// Right-to-left columns, bottom-to-top within each column.
    BttRtl,
}

impl ReannotateDirection {
    fn axes(self) -> (bool, bool, bool) {
        // (row_major, primary_asc, secondary_asc)
        match self {
            Self::LtrTtb => (true, true, true),
            Self::RtlTtb => (true, true, false),
            Self::LtrBtt => (true, false, true),
            Self::RtlBtt => (true, false, false),
            Self::TtbLtr => (false, true, true),
            Self::BttLtr => (false, true, false),
            Self::TtbRtl => (false, false, true),
            Self::BttRtl => (false, false, false),
        }
    }
}

/// Which board side(s) to re-annotate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReannotateSide {
    Front,
    Back,
    #[default]
    Both,
}

impl ReannotateSide {
    fn matches(self, layer: LayerId) -> bool {
        match self {
            Self::Front => layer == LayerId::F_CU,
            Self::Back => layer == LayerId::B_CU,
            Self::Both => true,
        }
    }
}

/// Options for [`reannotate_components`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReannotateOptions {
    pub direction: ReannotateDirection,
    pub side: ReannotateSide,
    pub start: u32,
    pub tolerance: Nm,
    pub keep_locked: bool,
    /// Optional list of footprint UUIDs to restrict re-annotation to; `None` means all.
    pub scope: Option<Vec<String>>,
}

impl Default for ReannotateOptions {
    fn default() -> Self {
        Self {
            direction: ReannotateDirection::LtrTtb,
            side: ReannotateSide::Both,
            start: 1,
            tolerance: 1_000_000,
            keep_locked: true,
            scope: None,
        }
    }
}

/// A single reference designator change produced by [`reannotate_components`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReannotateChange {
    pub uuid: String,
    pub old_ref: String,
    pub new_ref: String,
}

/// Result of [`reannotate_components`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReannotateOutcome {
    pub ops: Vec<Op>,
    pub changes: Vec<ReannotateChange>,
    pub kept_locked: Vec<String>,
}

impl ReannotateOutcome {
    /// Human-readable summary of the re-annotation result.
    pub fn describe(&self) -> String {
        let mut parts = vec![format!("re-annotated {} component(s)", self.changes.len())];
        if !self.kept_locked.is_empty() {
            parts.push(format!("{} locked kept", self.kept_locked.len()));
        }
        parts.join("; ")
    }
}

/// Parse a direction string (e.g. `ltr-ttb`, `left-to-right,top-to-bottom`, `ttb-ltr`).
pub fn parse_reannotate_direction(raw: &str) -> Result<ReannotateDirection, EngineError> {
    let norm: String = raw
        .trim()
        .to_ascii_lowercase()
        .replace("left-to-right", "ltr")
        .replace("right-to-left", "rtl")
        .replace("top-to-bottom", "ttb")
        .replace("bottom-to-top", "btt")
        .replace("left-right", "ltr")
        .replace("right-left", "rtl")
        .replace("top-bottom", "ttb")
        .replace("bottom-top", "btt")
        .replace([',', ' ', '_'], "-");
    let norm = norm.trim_matches('-');
    match norm {
        "" | "ltr-ttb" | "lr-tb" | "ltr" => Ok(ReannotateDirection::LtrTtb),
        "rtl-ttb" | "rl-tb" | "rtl" => Ok(ReannotateDirection::RtlTtb),
        "ltr-btt" | "lr-bt" => Ok(ReannotateDirection::LtrBtt),
        "rtl-btt" | "rl-bt" => Ok(ReannotateDirection::RtlBtt),
        "ttb-ltr" | "tb-lr" | "ttb" => Ok(ReannotateDirection::TtbLtr),
        "btt-ltr" | "bt-lr" | "btt" => Ok(ReannotateDirection::BttLtr),
        "ttb-rtl" | "tb-rl" => Ok(ReannotateDirection::TtbRtl),
        "btt-rtl" | "bt-rl" => Ok(ReannotateDirection::BttRtl),
        _ => Err(EngineError(format!(
            "unknown direction '{raw}'; expected e.g. 'ltr-ttb', 'rtl-ttb', 'ttb-ltr', or 'left-to-right,top-to-bottom'"
        ))),
    }
}

/// Parse a board side string (`front`, `back`, `both`).
pub fn parse_reannotate_side(raw: &str) -> Result<ReannotateSide, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "both" | "all" => Ok(ReannotateSide::Both),
        "front" | "f.cu" | "top" => Ok(ReannotateSide::Front),
        "back" | "b.cu" | "bottom" => Ok(ReannotateSide::Back),
        other => Err(EngineError(format!(
            "side must be 'front', 'back', or 'both', not '{other}'"
        ))),
    }
}

/// Extract the reference prefix by stripping trailing digits and `?` placeholders.
fn ref_prefix(reference: &str) -> Option<&str> {
    let prefix = reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
    if prefix.is_empty() {
        None
    } else {
        Some(prefix)
    }
}

fn cmp_axis(a: Nm, b: Nm, asc: bool) -> Ordering {
    if asc { a.cmp(&b) } else { b.cmp(&a) }
}

fn update_footprint_reference(fp: &mut Footprint, new_ref: String) {
    let old_ref = fp.reference.clone();
    fp.reference = new_ref.clone();
    if let Some(rf) = fp.field_mut("Reference") {
        rf.text = new_ref.clone();
    }
    for g in &mut fp.graphics {
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && !old_ref.is_empty()
            && item.text == old_ref
        {
            item.text = new_ref.clone();
        }
    }
}

/// Compute single-commit operations that renumber reference designators geographically.
pub fn reannotate_components(
    snapshot: &Snapshot,
    options: ReannotateOptions,
) -> Result<ReannotateOutcome, EngineError> {
    if options.tolerance < 0 {
        return Err(EngineError("tolerance must be >= 0".into()));
    }

    let scope_set: Option<HashSet<&str>> = options
        .scope
        .as_ref()
        .map(|v| v.iter().map(String::as_str).collect());

    let mut targets: Vec<&Footprint> = Vec::new();
    let mut used_refs: HashSet<String> = HashSet::new();
    let mut kept_locked: Vec<String> = Vec::new();

    for fp in &snapshot.board.footprints {
        let in_scope = scope_set
            .as_ref()
            .is_none_or(|s| s.contains(fp.uuid.as_str()));
        let eligible_ref =
            !fp.reference.is_empty() && !fp.reference.starts_with('#') && ref_prefix(&fp.reference).is_some();
        let locked = options.keep_locked
            && (fp.locked || is_locked(&snapshot.board, &fp.uuid));

        if in_scope && options.side.matches(fp.layer) && eligible_ref {
            if locked {
                kept_locked.push(fp.reference.clone());
                used_refs.insert(fp.reference.clone());
            } else {
                targets.push(fp);
            }
        } else if !fp.reference.is_empty() {
            used_refs.insert(fp.reference.clone());
        }
    }

    if targets.is_empty() {
        return Ok(ReannotateOutcome {
            ops: Vec::new(),
            changes: Vec::new(),
            kept_locked,
        });
    }

    let (row_major, primary_asc, secondary_asc) = options.direction.axes();
    let primary = |fp: &Footprint| if row_major { fp.pos.y } else { fp.pos.x };
    let secondary = |fp: &Footprint| if row_major { fp.pos.x } else { fp.pos.y };

    // 1. Sort by primary axis, breaking ties deterministically.
    targets.sort_by(|a, b| {
        cmp_axis(primary(a), primary(b), primary_asc)
            .then_with(|| cmp_axis(secondary(a), secondary(b), secondary_asc))
            .then_with(|| a.layer.cmp(&b.layer))
            .then_with(|| a.uuid.cmp(&b.uuid))
    });

    // 2. Group into bands within grid tolerance and sort each band along the secondary axis.
    let mut ordered: Vec<&Footprint> = Vec::with_capacity(targets.len());
    let mut band_start = 0;
    while band_start < targets.len() {
        let anchor = primary(targets[band_start]);
        let mut band_end = band_start + 1;
        while band_end < targets.len()
            && (primary(targets[band_end]) - anchor).abs() <= options.tolerance
        {
            band_end += 1;
        }
        let band = &mut targets[band_start..band_end];
        band.sort_by(|a, b| {
            cmp_axis(secondary(a), secondary(b), secondary_asc)
                .then_with(|| cmp_axis(primary(a), primary(b), primary_asc))
                .then_with(|| a.layer.cmp(&b.layer))
                .then_with(|| a.uuid.cmp(&b.uuid))
        });
        ordered.extend(band.iter().copied());
        band_start = band_end;
    }

    // 3. Number each prefix group sequentially from `options.start`, skipping occupied refs.
    let mut by_prefix: BTreeMap<&str, Vec<&Footprint>> = BTreeMap::new();
    for fp in ordered {
        if let Some(prefix) = ref_prefix(&fp.reference) {
            by_prefix.entry(prefix).or_default().push(fp);
        }
    }

    let mut ops = Vec::new();
    let mut changes = Vec::new();

    for (prefix, group) in by_prefix {
        let mut n = options.start;
        for fp in group {
            let new_ref = loop {
                let candidate = format!("{prefix}{n}");
                n = n.saturating_add(1);
                if used_refs.insert(candidate.clone()) {
                    break candidate;
                }
            };
            if fp.reference != new_ref {
                let mut updated = fp.clone();
                let old_ref = updated.reference.clone();
                update_footprint_reference(&mut updated, new_ref.clone());
                ops.push(Op::Replace(Item::Footprint(updated)));
                changes.push(ReannotateChange {
                    uuid: fp.uuid.clone(),
                    old_ref,
                    new_ref,
                });
            }
        }
    }

    Ok(ReannotateOutcome {
        ops,
        changes,
        kept_locked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_direction_variants() {
        assert_eq!(
            parse_reannotate_direction("left-to-right,top-to-bottom").unwrap(),
            ReannotateDirection::LtrTtb
        );
        assert_eq!(
            parse_reannotate_direction("rtl-btt").unwrap(),
            ReannotateDirection::RtlBtt
        );
        assert_eq!(
            parse_reannotate_direction("top-to-bottom,left-to-right").unwrap(),
            ReannotateDirection::TtbLtr
        );
        assert!(parse_reannotate_direction("diagonal").is_err());
    }

    #[test]
    fn ref_prefix_strips_digits_and_question_marks() {
        assert_eq!(ref_prefix("R12"), Some("R"));
        assert_eq!(ref_prefix("IC3"), Some("IC"));
        assert_eq!(ref_prefix("R?"), Some("R"));
        assert_eq!(ref_prefix("?"), None);
        assert_eq!(ref_prefix("123"), None);
    }
}
