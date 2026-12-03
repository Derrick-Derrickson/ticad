//! Net-class and rule-resolved routing sizes, track width overrides (REQ_RTE_017),
//! and rule-permitted via size selection (REQ_RTE_018).

use std::cmp::Ordering;
use ticad_geom::{ItemRef, Prim};
use ticad_model::defaults::ViaSize;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{Board, LayerId, NetId};
use ticad_rules::{Resolver, RuleKind, Subject};

/// Resolved routing dimensions and rule limits for a net, layer, and head position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedSizes {
    /// Preferred track width (nm), clamped to rule limits.
    pub track_width: Nm,
    /// Allowed track width range `(min, max)` from board minimums and rules.
    pub track_width_limits: (Option<Nm>, Option<Nm>),
    /// Resolved minimum clearance (nm) for the net at the head.
    pub clearance: Nm,
    /// Preferred via diameter (nm), clamped to rule limits and annular ring.
    pub via_size: Nm,
    /// Preferred via drill diameter (nm), clamped to rule limits.
    pub via_drill: Nm,
    /// Allowed via diameter range `(min, max)`.
    pub via_size_limits: (Option<Nm>, Option<Nm>),
    /// Allowed via drill range `(min, max)`.
    pub via_drill_limits: (Option<Nm>, Option<Nm>),
    /// Allowed via annular width range `(min, max)`.
    pub annular_limits: (Option<Nm>, Option<Nm>),
    /// Resolved differential-pair trace width (nm), if set by net class or rules.
    pub diff_pair_width: Option<Nm>,
    /// Resolved differential-pair gap (nm), if set by net class or rules.
    pub diff_pair_gap: Option<Nm>,
    /// Resolved differential-pair via gap (nm), if set by net class.
    pub diff_pair_via_gap: Option<Nm>,
}

/// Resolve track width, clearance, via size, and differential-pair dimensions for `net`
/// on `layer` at `head` from its net class and any design rules that apply there.
pub fn resolve_sizes(b: &Board, net: NetId, layer: LayerId, head: Point) -> ResolvedSizes {
    let r = &b.rules;
    let res = Resolver::new(b);
    let head_prim = Prim::cap(head, head, 1);
    let prims = std::slice::from_ref(&head_prim);
    let track_sub = Subject { item: ItemRef::Track(u32::MAX), net, prims };
    let via_sub = Subject { item: ItemRef::Via(u32::MAX), net, prims };

    let wv = res.value_extended(b, &RuleKind::TrackWidth, track_sub, Some(layer));
    let track_min = wv.min.map_or(r.min_track_width, |m| m.max(r.min_track_width));
    let track_width = wv.preferred().unwrap_or(r.min_track_width).max(track_min);

    let cv = res.value_extended(b, &RuleKind::Clearance, track_sub, Some(layer));
    let clearance = cv
        .preferred()
        .or(cv.min)
        .unwrap_or_else(|| b.net_clearance(net).max(r.min_clearance))
        .max(r.min_clearance);

    let vs = res.via_style(b, via_sub);
    let av = res.value_extended(b, &RuleKind::AnnularWidth, via_sub, None);
    let annular_min = av.min.map_or(r.min_annular_ring, |m| m.max(r.min_annular_ring));

    let dpw = res.value_extended(b, &RuleKind::DiffPairWidth, track_sub, Some(layer));
    let dpg = res.value_extended(b, &RuleKind::DiffPairGap, track_sub, Some(layer));
    let diff_pair_via_gap = b.net_params(net).map(|c| c.diff_pair_via_gap).filter(|v| *v > 0);

    ResolvedSizes {
        track_width,
        track_width_limits: (Some(track_min), wv.max),
        clearance,
        via_size: vs.size,
        via_drill: vs.drill,
        via_size_limits: (Some(vs.size_limits.0.map_or(r.min_via_diameter, |m| m.max(r.min_via_diameter))), vs.size_limits.1),
        via_drill_limits: (Some(vs.drill_limits.0.map_or(r.min_through_hole, |m| m.max(r.min_through_hole))), vs.drill_limits.1),
        annular_limits: (Some(annular_min), av.max),
        diff_pair_width: dpw.preferred().filter(|v| *v > 0),
        diff_pair_gap: dpg.preferred().filter(|v| *v > 0),
        diff_pair_via_gap,
    }
}

fn format_limits(limits: (Option<Nm>, Option<Nm>)) -> String {
    format!(
        "{} to {}",
        limits.0.map_or_else(|| "-".into(), fmt_mm),
        limits.1.map_or_else(|| "-".into(), fmt_mm)
    )
}

/// Validate a candidate track width against board minimums and rule limits, returning the
/// range in the error message if out of bounds.
pub fn validate_track_width(b: &Board, limits: (Option<Nm>, Option<Nm>), width: Nm) -> Result<Nm, String> {
    if width <= 0 {
        return Err(format!("width must be positive, got {}", fmt_mm(width)));
    }
    if width < b.rules.min_track_width {
        return Err(format!(
            "width {} is below the board minimum track width {} (rule limits {})",
            fmt_mm(width),
            fmt_mm(b.rules.min_track_width),
            format_limits(limits)
        ));
    }
    if limits.0.is_some_and(|m| width < m) || limits.1.is_some_and(|m| width > m) {
        return Err(format!(
            "width {} is outside the track width rule limits {}",
            fmt_mm(width),
            format_limits(limits)
        ));
    }
    Ok(width)
}

/// Return the board's predefined track widths permitted by `limits`, sorted ascending and deduplicated.
pub fn permitted_track_widths(b: &Board, limits: (Option<Nm>, Option<Nm>)) -> Vec<Nm> {
    let mut widths: Vec<Nm> = b
        .sizes
        .track_widths
        .iter()
        .copied()
        .filter(|&w| validate_track_width(b, limits, w).is_ok())
        .collect();
    widths.sort_unstable();
    widths.dedup();
    widths
}

/// Check whether `via` satisfies board minimums, via diameter, hole size, and annular width rules.
pub fn is_via_permitted(b: &Board, resolved: &ResolvedSizes, via: ViaSize) -> Result<(), String> {
    if via.diameter <= 0 || via.drill <= 0 {
        return Err("via diameter and drill must be positive".into());
    }
    if via.drill >= via.diameter {
        return Err(format!(
            "via drill {} must be smaller than diameter {}",
            fmt_mm(via.drill),
            fmt_mm(via.diameter)
        ));
    }
    let (s_min, s_max) = resolved.via_size_limits;
    if via.diameter < b.rules.min_via_diameter
        || s_min.is_some_and(|m| via.diameter < m)
        || s_max.is_some_and(|m| via.diameter > m)
    {
        return Err(format!(
            "via diameter {} is outside the rule limits {}",
            fmt_mm(via.diameter),
            format_limits(resolved.via_size_limits)
        ));
    }
    let (d_min, d_max) = resolved.via_drill_limits;
    if via.drill < b.rules.min_through_hole
        || d_min.is_some_and(|m| via.drill < m)
        || d_max.is_some_and(|m| via.drill > m)
    {
        return Err(format!(
            "via drill {} is outside the hole size rule limits {}",
            fmt_mm(via.drill),
            format_limits(resolved.via_drill_limits)
        ));
    }
    let annular = (via.diameter - via.drill) / 2;
    let (a_min, a_max) = resolved.annular_limits;
    if annular < b.rules.min_annular_ring
        || a_min.is_some_and(|m| annular < m)
        || a_max.is_some_and(|m| annular > m)
    {
        return Err(format!(
            "via annular ring {} is outside the rule limits {}",
            fmt_mm(annular),
            format_limits(resolved.annular_limits)
        ));
    }
    Ok(())
}

/// Return the board's predefined via sizes permitted by `resolved`, sorted by `(diameter, drill)` and deduplicated.
pub fn permitted_via_sizes(b: &Board, resolved: &ResolvedSizes) -> Vec<ViaSize> {
    let mut vias: Vec<ViaSize> = b
        .sizes
        .via_sizes
        .iter()
        .copied()
        .filter(|&v| is_via_permitted(b, resolved, v).is_ok())
        .collect();
    vias.sort_unstable_by_key(|v| (v.diameter, v.drill));
    vias.dedup();
    vias
}

fn step_in_sorted<T: Copy + PartialEq>(
    items: &[T],
    current: T,
    cmp: impl Fn(&T, &T) -> Ordering,
    next: bool,
    empty_err: &str,
) -> Result<T, String> {
    if items.is_empty() {
        return Err(empty_err.to_owned());
    }
    if let Some(pos) = items.iter().position(|item| *item == current) {
        let idx = if next {
            (pos + 1) % items.len()
        } else {
            (pos + items.len() - 1) % items.len()
        };
        return Ok(items[idx]);
    }
    if next {
        Ok(items
            .iter()
            .copied()
            .find(|item| cmp(item, &current) == Ordering::Greater)
            .unwrap_or(items[0]))
    } else {
        Ok(items
            .iter()
            .copied()
            .rfind(|item| cmp(item, &current) == Ordering::Less)
            .unwrap_or(items[items.len() - 1]))
    }
}

/// Step to the next (`next = true`) or previous (`next = false`) permitted predefined track width.
pub fn step_track_width(permitted: &[Nm], current: Nm, next: bool) -> Result<Nm, String> {
    step_in_sorted(
        permitted,
        current,
        Ord::cmp,
        next,
        "no rule-permitted predefined track widths available on this board",
    )
}

/// Step to the next (`next = true`) or previous (`next = false`) permitted predefined via size.
pub fn step_via_size(permitted: &[ViaSize], current: ViaSize, next: bool) -> Result<ViaSize, String> {
    step_in_sorted(
        permitted,
        current,
        |a, b| (a.diameter, a.drill).cmp(&(b.diameter, b.drill)),
        next,
        "no rule-permitted predefined via sizes available on this board",
    )
}

/// Parse a `NAME` argument for `route.via_size`: either `"<diameter>/<drill>"` (with optional
/// unit, default mm) or a diameter matching a unique entry in `permitted`.
pub fn parse_via_size_arg(arg: &str, permitted: &[ViaSize]) -> Result<ViaSize, String> {
    let t = arg.trim();
    if let Some((sz, dr)) = t.split_once('/') {
        let diameter = parse_length(sz.trim(), LengthUnit::Mm)
            .map_err(|e| format!("invalid via diameter '{sz}': {e}"))?;
        let drill = parse_length(dr.trim(), LengthUnit::Mm)
            .map_err(|e| format!("invalid via drill '{dr}': {e}"))?;
        return Ok(ViaSize { diameter, drill });
    }
    if let Ok(diameter) = parse_length(t, LengthUnit::Mm) {
        let matches: Vec<ViaSize> = permitted.iter().copied().filter(|v| v.diameter == diameter).collect();
        return match matches.as_slice() {
            [only] => Ok(*only),
            [] => Err(format!(
                "no rule-permitted predefined via with diameter {} (use '<diameter>/<drill>', e.g. '0.6/0.3')",
                fmt_mm(diameter)
            )),
            _ => Err(format!(
                "multiple predefined vias have diameter {} (specify '<diameter>/<drill>')",
                fmt_mm(diameter)
            )),
        };
    }
    Err(format!(
        "invalid via size '{arg}' (expected '<diameter>/<drill>', 'next', 'previous', or 'rule')"
    ))
}

/// Format a [`ViaSize`] as `<diameter>/<drill>mm`.
pub fn fmt_via_size(v: ViaSize) -> String {
    format!("{}/{}mm", fmt_mm(v.diameter), fmt_mm(v.drill))
}
