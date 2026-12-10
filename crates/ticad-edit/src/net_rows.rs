//! Headless net-inspector row model: per-net statistics, sorting, filtering, and grouping
//! (T2.114, REQ_RUL_177, ARCH_UI_010; groundwork for REQ_UI_103).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ticad_conn::Connectivity;
use ticad_model::board::{glob_match, Board, NetId};
use ticad_model::netclass::classes_of_net;
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::units::Nm;
use ticad_geom::ItemRef;
use ticad_rules::model::{MinOptMax, RuleKind};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;

use crate::inspect_report::format_length_readout;
use crate::props::track_length;

/// Columns of the Nets panel table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetColumn {
    Name,
    NetClass,
    PadCount,
    ViaCount,
    RoutedLength,
    UnroutedCount,
}

impl NetColumn {
    /// All columns in display order.
    pub const ALL: [NetColumn; 6] = [
        NetColumn::Name,
        NetColumn::NetClass,
        NetColumn::PadCount,
        NetColumn::ViaCount,
        NetColumn::RoutedLength,
        NetColumn::UnroutedCount,
    ];
}

/// A single net's summary row in the Nets inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRow {
    pub net_id: NetId,
    pub name: String,
    pub net_class: String,
    pub pad_count: usize,
    pub via_count: usize,
    pub routed_length_nm: Nm,
    pub unrouted_count: usize,
    pub constraint_value: Option<String>,
}

/// Sort specification for net rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetSort {
    pub col: NetColumn,
    pub descending: bool,
}

/// Grouping mode for net rows (REQ_RUL_177).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NetGroupBy {
    #[default]
    None,
    Column(NetColumn),
    NetClass,
    Constraint(RuleKind),
    UserGroups,
}

/// A user-defined group of nets matched by name patterns (`*` and `?` globs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserNetGroup {
    pub name: String,
    pub patterns: Vec<String>,
}

impl UserNetGroup {
    /// Returns `true` if `net_name` matches any pattern in this group.
    pub fn matches(&self, net_name: &str) -> bool {
        self.patterns
            .iter()
            .any(|pat| !pat.is_empty() && glob_match(pat, net_name))
    }
}

/// Filter criteria for net rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetFilter {
    pub query: String,
    pub net_class: Option<String>,
    pub user_group: Option<String>,
    pub constraint: Option<String>,
}

/// One group of net rows in the projected output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetGroupProjection {
    pub key: String,
    pub rows: Vec<NetRow>,
}

/// Common design-rule constraint kinds offered for grouping/filtering nets.
pub const NET_CONSTRAINT_KINDS: &[RuleKind] = &[
    RuleKind::Clearance,
    RuleKind::TrackWidth,
    RuleKind::ViaDiameter,
    RuleKind::HoleSize,
    RuleKind::DiffPairWidth,
    RuleKind::DiffPairGap,
    RuleKind::Length,
    RuleKind::Delay,
];

/// Build all net rows for `board` in a single linear pass over board items.
pub fn build_net_rows(
    board: &Board,
    conn: Option<&Connectivity>,
    constraint: Option<&RuleKind>,
    unit: LengthUnit,
) -> Vec<NetRow> {
    let net_count = board.nets.len();
    if net_count <= 1 {
        return Vec::new();
    }

    let mut pad_counts = vec![0usize; net_count];
    for fp in board.footprints.iter() {
        for pad in &fp.pads {
            let idx = pad.net.0 as usize;
            if idx < net_count {
                pad_counts[idx] += 1;
            }
        }
    }

    let mut via_counts = vec![0usize; net_count];
    for via in board.vias.iter() {
        let idx = via.net.0 as usize;
        if idx < net_count {
            via_counts[idx] += 1;
        }
    }

    let mut routed_lengths = vec![0i64; net_count];
    for track in board.tracks.iter() {
        let idx = track.net.0 as usize;
        if idx < net_count {
            routed_lengths[idx] = routed_lengths[idx].saturating_add(track_length(track));
        }
    }

    let mut unrouted_counts = vec![0usize; net_count];
    if let Some(c) = conn {
        for edge in &c.ratsnest {
            let idx = edge.net.0 as usize;
            if idx < net_count {
                unrouted_counts[idx] += 1;
            }
        }
    }

    let resolver = constraint.map(|_| Resolver::new(board));

    let mut rows = Vec::with_capacity(net_count - 1);
    for idx in 1..net_count {
        let id = NetId(idx as u32);
        let name = board.net_name(id);
        if name.is_empty() {
            continue;
        }
        let class_indices = classes_of_net(board, id);
        let net_class = if class_indices.is_empty() {
            "Default".to_owned()
        } else {
            class_indices
                .into_iter()
                .map(|ci| board.rules.netclasses()[ci].name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };

        let constraint_value = match (constraint, resolver.as_ref()) {
            (Some(kind), Some(res)) => {
                let subj = Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: id,
                    prims: &[],
                };
                let val = res.value(board, kind, subj, None);
                Some(format_constraint_value(kind, &val, unit))
            }
            _ => None,
        };

        rows.push(NetRow {
            net_id: id,
            name: name.to_owned(),
            net_class,
            pad_count: pad_counts[idx],
            via_count: via_counts[idx],
            routed_length_nm: routed_lengths[idx],
            unrouted_count: unrouted_counts[idx],
            constraint_value,
        });
    }
    rows
}

/// Format a resolved `MinOptMax` constraint value as a human-readable group/cell string.
pub fn format_constraint_value(kind: &RuleKind, v: &MinOptMax, unit: LengthUnit) -> String {
    let fmt = |val: Nm| -> String {
        match kind {
            RuleKind::Delay => format!("{val} ps"),
            RuleKind::ViaCount | RuleKind::ThermalSpokeCount => format!("{val}"),
            RuleKind::SolderPasteRelMargin => format!("{:.2}%", val as f64 / 10_000.0),
            RuleKind::ThermalSpokeAngle => format!("{:.1}°", val as f64 / 1_000.0),
            _ => format_length_single(val, unit),
        }
    };

    match (v.min, v.opt, v.max) {
        (None, None, None) => "Unconstrained".to_owned(),
        (Some(mn), Some(op), None) if mn == op => fmt(mn),
        (Some(mn), Some(op), None) => format!("{} (≥ {})", fmt(op), fmt(mn)),
        (Some(mn), None, None) => format!("≥ {}", fmt(mn)),
        (None, None, Some(mx)) => format!("≤ {}", fmt(mx)),
        (None, Some(op), None) => fmt(op),
        (Some(mn), None, Some(mx)) => format!("{} .. {}", fmt(mn), fmt(mx)),
        (Some(mn), Some(op), Some(mx)) => {
            format!("{} / {} / {}", fmt(mn), fmt(op), fmt(mx))
        }
        (None, Some(op), Some(mx)) => format!("{} (≤ {})", fmt(op), fmt(mx)),
    }
}

fn format_length_single(nm: Nm, unit: LengthUnit) -> String {
    let precision = match unit {
        LengthUnit::Mm => 4,
        LengthUnit::Mil => 2,
        LengthUnit::In => 4,
        LengthUnit::Um => 1,
    };
    let label = match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    };
    let s = format_length(nm, unit, precision);
    let trimmed = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s.as_str()
    };
    format!("{trimmed} {label}")
}

/// Return the first matching user-defined group name for `net_name`, or `"Ungrouped"`.
pub fn match_user_group<'a>(net_name: &str, groups: &'a [UserNetGroup]) -> &'a str {
    groups
        .iter()
        .find(|g| g.matches(net_name))
        .map_or("Ungrouped", |g| g.name.as_str())
}

fn row_matches_filter(
    row: &NetRow,
    filter: &NetFilter,
    user_groups: &[UserNetGroup],
    unit: LengthUnit,
) -> bool {
    if let Some(nc) = &filter.net_class
        && !nc.is_empty()
        && !row.net_class.eq_ignore_ascii_case(nc)
    {
        return false;
    }
    if let Some(ug) = &filter.user_group
        && !ug.is_empty()
        && !match_user_group(&row.name, user_groups).eq_ignore_ascii_case(ug)
    {
        return false;
    }
    if let Some(cv) = &filter.constraint
        && !cv.is_empty()
        && row.constraint_value.as_deref() != Some(cv.as_str())
    {
        return false;
    }

    let q = filter.query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let len_str = format_length_readout(row.routed_length_nm, unit).to_ascii_lowercase();
    let user_grp = match_user_group(&row.name, user_groups).to_ascii_lowercase();
    row.name.to_ascii_lowercase().contains(&q)
        || row.net_class.to_ascii_lowercase().contains(&q)
        || row.pad_count.to_string().contains(&q)
        || row.via_count.to_string().contains(&q)
        || len_str.contains(&q)
        || row.unrouted_count.to_string().contains(&q)
        || row
            .constraint_value
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
        || (!user_groups.is_empty() && user_grp.contains(&q))
}

fn cmp_rows(a: &NetRow, b: &NetRow, col: NetColumn) -> std::cmp::Ordering {
    let ord = match col {
        NetColumn::Name => a
            .name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name)),
        NetColumn::NetClass => a
            .net_class
            .to_ascii_lowercase()
            .cmp(&b.net_class.to_ascii_lowercase())
            .then_with(|| a.net_class.cmp(&b.net_class)),
        NetColumn::PadCount => a.pad_count.cmp(&b.pad_count),
        NetColumn::ViaCount => a.via_count.cmp(&b.via_count),
        NetColumn::RoutedLength => a.routed_length_nm.cmp(&b.routed_length_nm),
        NetColumn::UnroutedCount => a.unrouted_count.cmp(&b.unrouted_count),
    };
    ord.then_with(|| a.name.cmp(&b.name))
}

fn column_group_key(row: &NetRow, col: NetColumn, unit: LengthUnit) -> String {
    match col {
        NetColumn::Name => row.name.clone(),
        NetColumn::NetClass => row.net_class.clone(),
        NetColumn::PadCount => row.pad_count.to_string(),
        NetColumn::ViaCount => row.via_count.to_string(),
        NetColumn::RoutedLength => format_length_readout(row.routed_length_nm, unit),
        NetColumn::UnroutedCount => row.unrouted_count.to_string(),
    }
}

/// Filter, sort, and group `rows` according to `filter`, `sort`, and `group_by`.
pub fn project_net_rows(
    rows: &[NetRow],
    filter: &NetFilter,
    sort: Option<NetSort>,
    group_by: &NetGroupBy,
    user_groups: &[UserNetGroup],
    unit: LengthUnit,
) -> Vec<NetGroupProjection> {
    let mut matching: Vec<NetRow> = rows
        .iter()
        .filter(|r| row_matches_filter(r, filter, user_groups, unit))
        .cloned()
        .collect();

    if let Some(NetSort { col, descending }) = sort {
        matching.sort_by(|a, b| {
            let ord = cmp_rows(a, b, col);
            if descending {
                ord.reverse()
            } else {
                ord
            }
        });
    }

    match group_by {
        NetGroupBy::None => vec![NetGroupProjection {
            key: String::new(),
            rows: matching,
        }],
        NetGroupBy::Column(col) => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                let key = column_group_key(&row, *col, unit);
                groups.entry(key).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::NetClass => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                groups.entry(row.net_class.clone()).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::Constraint(_) => {
            let mut groups: BTreeMap<String, Vec<NetRow>> = BTreeMap::new();
            for row in matching {
                let key = row
                    .constraint_value
                    .clone()
                    .unwrap_or_else(|| "Unconstrained".to_owned());
                groups.entry(key).or_default().push(row);
            }
            groups
                .into_iter()
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect()
        }
        NetGroupBy::UserGroups => {
            let mut buckets: Vec<(String, Vec<NetRow>)> = user_groups
                .iter()
                .map(|g| (g.name.clone(), Vec::new()))
                .collect();
            let mut ungrouped = Vec::new();
            for row in matching {
                if let Some(pos) = user_groups.iter().position(|g| g.matches(&row.name)) {
                    buckets[pos].1.push(row);
                } else {
                    ungrouped.push(row);
                }
            }
            let mut out: Vec<NetGroupProjection> = buckets
                .into_iter()
                .filter(|(_, rows)| !rows.is_empty())
                .map(|(key, rows)| NetGroupProjection { key, rows })
                .collect();
            if !ungrouped.is_empty() {
                out.push(NetGroupProjection {
                    key: "Ungrouped".to_owned(),
                    rows: ungrouped,
                });
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_net_group_matches_globs() {
        let g = UserNetGroup {
            name: "USB".into(),
            patterns: vec!["USB_*".into(), "OTG_?".into()],
        };
        assert!(g.matches("USB_D+"));
        assert!(g.matches("OTG_A"));
        assert!(!g.matches("GND"));
    }

    #[test]
    fn empty_board_produces_no_net_rows() {
        let b = Board::new();
        let rows = build_net_rows(&b, None, None, LengthUnit::Mm);
        assert!(rows.is_empty());
    }
}
