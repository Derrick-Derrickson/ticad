//! Rules carried in the netlist (net classes, differential pairs, rule directives, and length
//! groups), schematic-origin tracking, and `netlist.rule_diff` (REQ_RUL_025, REQ_RUL_026).

use crate::eco::plan::{Change, ChangeId, ChangeKind};
use crate::structure::Netlist;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use ticad_core::Op;
use ticad_model::diffpair::{DiffPair, PairSource};
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, NetGroups, Reference};
use ticad_model::{Board, NetClass, Nm, Value};
use ticad_rules::file::write_rules;
use ticad_rules::model::{Rule, RuleSet};
use ticad_sexpr::Sexpr;

/// A length/matched group carried in a netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistLengthGroup {
    pub group: NetGroup,
    pub matched: Option<MatchedGroup>,
}

/// All rule definitions carried in a netlist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetlistRules {
    pub netclasses: Vec<NetClass>,
    /// Net class name -> explicit member net names from `(nets ...)` inside `(netclass ...)`.
    pub netclass_nets: BTreeMap<String, Vec<String>>,
    pub diff_pairs: Vec<DiffPair>,
    pub directives: Vec<Rule>,
    /// Canonical S-expression text of each directive, keyed by rule name.
    pub directive_texts: BTreeMap<String, String>,
    pub length_groups: Vec<NetlistLengthGroup>,
}

/// Names of rules on a board that originated from a schematic/netlist import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchematicRuleOrigins {
    pub netclasses: BTreeSet<String>,
    /// Schematic-owned member nets per netclass (from `(netclass ... (nets ...))`).
    #[serde(default)]
    pub netclass_nets: BTreeMap<String, BTreeSet<String>>,
    pub diff_pairs: BTreeSet<String>,
    pub directives: BTreeSet<String>,
    pub length_groups: BTreeSet<String>,
}

impl SchematicRuleOrigins {
    pub fn from_board(board: &Board) -> Self {
        if board.schematic_rule_origins.is_empty() {
            return Self::default();
        }
        serde_json::from_str(&board.schematic_rule_origins).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.netclasses.is_empty()
            && self.netclass_nets.is_empty()
            && self.diff_pairs.is_empty()
            && self.directives.is_empty()
            && self.length_groups.is_empty()
    }

    pub fn to_json(&self) -> String {
        if self.is_empty() {
            String::new()
        } else {
            serde_json::to_string(self).unwrap_or_default()
        }
    }
}

fn parse_len(s: &str) -> Option<Nm> {
    let s = s.trim();
    if let Some(v) = s.strip_suffix("mm") {
        return v.trim().parse::<f64>().ok().map(|m| (m * 1_000_000.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("mil") {
        return v.trim().parse::<f64>().ok().map(|m| (m * 25_400.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("in") {
        return v.trim().parse::<f64>().ok().map(|m| (m * 25_400_000.0).round() as Nm);
    }
    if let Some(v) = s.strip_suffix("um") {
        return v.trim().parse::<f64>().ok().map(|m| (m * 1000.0).round() as Nm);
    }
    s.parse::<f64>().ok().map(|m| (m * 1_000_000.0).round() as Nm)
}

fn parse_ps(s: &str) -> Option<i64> {
    s.trim().strip_suffix("ps").unwrap_or(s.trim()).trim().parse::<i64>().ok()
}

fn child_len(node: &Sexpr, key: &str) -> Option<Nm> {
    node.child(key).and_then(|c| c.arg(0)).and_then(|a| a.as_str()).and_then(parse_len)
}

fn child_str_list(node: &Sexpr, list_key: &str, item_key: &str) -> Vec<String> {
    let mut out = Vec::new();
    for c in node.children(list_key) {
        for a in c.args() {
            if let Some(s) = a.as_str()
                && !s.is_empty()
            {
                out.push(s.to_owned());
            }
        }
    }
    for c in node.children(item_key) {
        if let Some(s) = c.arg(0).and_then(|a| a.as_str())
            && !s.is_empty()
        {
            out.push(s.to_owned());
        }
    }
    out
}

fn item_name(node: &Sexpr) -> Option<String> {
    node.arg(0)
        .and_then(|a| a.as_str())
        .or_else(|| node.child_str("name"))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Parse net classes, differential pairs, rule directives, and length groups from a netlist S-expr.
pub fn parse_netlist_rules(tree: &Sexpr) -> NetlistRules {
    let mut out = NetlistRules::default();

    for ncs in tree.children("netclasses") {
        for nc in ncs.children("netclass") {
            let Some(name) = item_name(nc) else { continue };
            let priority = nc
                .child("priority")
                .and_then(|c| c.arg(0))
                .and_then(|a| a.as_str())
                .and_then(|s| s.parse::<i64>().ok());
            let patterns = child_str_list(nc, "patterns", "pattern");
            let nets = child_str_list(nc, "nets", "net");
            if !nets.is_empty() {
                out.netclass_nets.insert(name.clone(), nets);
            }
            out.netclasses.push(NetClass {
                name,
                clearance: child_len(nc, "clearance"),
                track_width: child_len(nc, "track_width"),
                via_diameter: child_len(nc, "via_diameter"),
                via_drill: child_len(nc, "via_drill"),
                diff_pair_gap: child_len(nc, "diff_pair_gap"),
                microvia_diameter: child_len(nc, "microvia_diameter"),
                microvia_drill: child_len(nc, "microvia_drill"),
                diff_pair_width: child_len(nc, "diff_pair_width"),
                diff_pair_via_gap: child_len(nc, "diff_pair_via_gap"),
                priority,
                patterns,
            });
        }
    }

    for dps in tree.children("diffpairs").chain(tree.children("diff_pairs")) {
        for dp in dps.children("diffpair").chain(dps.children("diff_pair")) {
            let Some(name) = item_name(dp) else { continue };
            let pos = dp
                .child_str("positive")
                .or_else(|| dp.child_str("pos"))
                .unwrap_or("")
                .to_owned();
            let neg = dp
                .child_str("negative")
                .or_else(|| dp.child_str("neg"))
                .unwrap_or("")
                .to_owned();
            if pos.is_empty() || neg.is_empty() {
                continue;
            }
            out.diff_pairs.push(DiffPair {
                name,
                positive: pos,
                negative: neg,
                source: PairSource::Explicit,
            });
        }
    }

    for rs in tree.children("rules").chain(tree.children("directives")) {
        for r in rs.children("rule") {
            let text = ticad_sexpr::to_compact(r);
            let parsed = RuleSet::parse(&text);
            for rule in parsed.0 {
                out.directive_texts.insert(rule.name.clone(), text.clone());
                out.directives.push(rule);
            }
        }
    }

    for lgs in tree.children("length_groups").chain(tree.children("net_groups")) {
        for g in lgs.children("group") {
            let Some(name) = item_name(g) else { continue };
            let mut members = Vec::new();
            for n in child_str_list(g, "nets", "net") {
                members.push(Member::Net(n));
            }
            for dp in child_str_list(g, "diffpairs", "diff_pair") {
                members.push(Member::DiffPair(dp));
            }
            let measure = match g.child_str("measure") {
                Some("delay") => Measure::Delay,
                _ => Measure::Length,
            };
            let parse_val = |s: &str| match measure {
                Measure::Length => parse_len(s),
                Measure::Delay => parse_ps(s),
            };
            let reference = g
                .child("target")
                .and_then(|c| c.arg(0))
                .and_then(|a| a.as_str())
                .and_then(parse_val)
                .map(Reference::Target)
                .unwrap_or(Reference::Longest);
            let tolerance = g
                .child("tolerance")
                .and_then(|c| c.arg(0))
                .and_then(|a| a.as_str())
                .and_then(parse_val);
            let has_matched = tolerance.is_some()
                || g.child("measure").is_some()
                || g.child("reference").is_some()
                || g.child("target").is_some();
            let matched = has_matched.then_some(MatchedGroup {
                group: name.clone(),
                measure,
                reference,
                tolerance: tolerance.unwrap_or(0),
            });
            out.length_groups.push(NetlistLengthGroup {
                group: NetGroup { name, members },
                matched,
            });
        }
    }

    out
}

fn same_rule(a: &Rule, b: &Rule) -> bool {
    let mut a = a.clone();
    a.priority = b.priority;
    a == *b
}

fn board_length_group(board: &Board, name: &str) -> Option<NetlistLengthGroup> {
    let group = board.net_groups.group(name)?.clone();
    let matched = board.net_groups.matched.iter().find(|m| m.group == name).cloned();
    Some(NetlistLengthGroup { group, matched })
}

/// Plan rule changes for `Eco` from the netlist's rules, respecting schematic vs board origins.
pub fn plan_rule_changes(board: &Board, nl: &Netlist) -> Vec<Change> {
    let origins = SchematicRuleOrigins::from_board(board);
    let mut changes = Vec::new();

    // 1. Net classes
    let nl_nc_names: BTreeSet<&str> = nl.rules.netclasses.iter().map(|c| c.name.as_str()).collect();
    for nc in &nl.rules.netclasses {
        let new_nets = nl.rules.netclass_nets.get(&nc.name).cloned().unwrap_or_default();
        if let Some(existing) = board.rules.netclasses().iter().find(|c| c.name == nc.name) {
            if !origins.netclasses.contains(&nc.name) {
                continue;
            }
            let orig_nets = origins.netclass_nets.get(&nc.name).cloned().unwrap_or_default();
            let new_nets_set: BTreeSet<String> = new_nets.iter().cloned().collect();
            if existing != nc || orig_nets != new_nets_set {
                changes.push(Change {
                    id: ChangeId(format!("rule:netclass:{}", nc.name)),
                    kind: ChangeKind::ImportNetClass {
                        name: nc.name.clone(),
                        old: Some(Box::new(existing.clone())),
                        new: Some(Box::new(nc.clone())),
                        nets: new_nets,
                    },
                    included: true,
                });
            }
        } else {
            changes.push(Change {
                id: ChangeId(format!("rule:netclass:{}", nc.name)),
                kind: ChangeKind::ImportNetClass {
                    name: nc.name.clone(),
                    old: None,
                    new: Some(Box::new(nc.clone())),
                    nets: new_nets,
                },
                included: true,
            });
        }
    }
    for name in &origins.netclasses {
        if !nl_nc_names.contains(name.as_str())
            && let Some(existing) = board.rules.netclasses().iter().find(|c| c.name == *name)
        {
            changes.push(Change {
                id: ChangeId(format!("rule:netclass:{name}")),
                kind: ChangeKind::ImportNetClass {
                    name: name.clone(),
                    old: Some(Box::new(existing.clone())),
                    new: None,
                    nets: Vec::new(),
                },
                included: true,
            });
        }
    }

    // 2. Differential pairs
    let nl_dp_names: BTreeSet<&str> = nl.rules.diff_pairs.iter().map(|p| p.name.as_str()).collect();
    for dp in &nl.rules.diff_pairs {
        if let Some(existing) = board.diff_pairs.iter().find(|p| p.name == dp.name) {
            if !origins.diff_pairs.contains(&dp.name) {
                continue;
            }
            if existing != dp {
                changes.push(Change {
                    id: ChangeId(format!("rule:diffpair:{}", dp.name)),
                    kind: ChangeKind::ImportDiffPair {
                        name: dp.name.clone(),
                        old: Some(existing.clone()),
                        new: Some(dp.clone()),
                    },
                    included: true,
                });
            }
        } else {
            changes.push(Change {
                id: ChangeId(format!("rule:diffpair:{}", dp.name)),
                kind: ChangeKind::ImportDiffPair {
                    name: dp.name.clone(),
                    old: None,
                    new: Some(dp.clone()),
                },
                included: true,
            });
        }
    }
    for name in &origins.diff_pairs {
        if !nl_dp_names.contains(name.as_str())
            && let Some(existing) = board.diff_pairs.iter().find(|p| p.name == *name)
        {
            changes.push(Change {
                id: ChangeId(format!("rule:diffpair:{name}")),
                kind: ChangeKind::ImportDiffPair {
                    name: name.clone(),
                    old: Some(existing.clone()),
                    new: None,
                },
                included: true,
            });
        }
    }

    // 3. Rule directives
    let board_rules = RuleSet::parse(&board.custom_rules);
    let nl_dir_names: BTreeSet<&str> = nl.rules.directives.iter().map(|r| r.name.as_str()).collect();
    for rule in &nl.rules.directives {
        let new_text = nl.rules.directive_texts.get(&rule.name).cloned().unwrap_or_default();
        if let Some(existing) = board_rules.iter().find(|r| r.name == rule.name) {
            if !origins.directives.contains(&rule.name) {
                continue;
            }
            if !same_rule(existing, rule) {
                changes.push(Change {
                    id: ChangeId(format!("rule:directive:{}", rule.name)),
                    kind: ChangeKind::ImportRuleDirective {
                        name: rule.name.clone(),
                        old_text: Some(format!("(rule \"{}\" ...)", existing.name)),
                        new_text: Some(new_text),
                    },
                    included: true,
                });
            }
        } else {
            changes.push(Change {
                id: ChangeId(format!("rule:directive:{}", rule.name)),
                kind: ChangeKind::ImportRuleDirective {
                    name: rule.name.clone(),
                    old_text: None,
                    new_text: Some(new_text),
                },
                included: true,
            });
        }
    }
    for name in &origins.directives {
        if !nl_dir_names.contains(name.as_str())
            && board_rules.iter().any(|r| r.name == *name)
        {
            changes.push(Change {
                id: ChangeId(format!("rule:directive:{name}")),
                kind: ChangeKind::ImportRuleDirective {
                    name: name.clone(),
                    old_text: Some(format!("(rule \"{name}\" ...)")),
                    new_text: None,
                },
                included: true,
            });
        }
    }

    // 4. Length groups
    let nl_lg_names: BTreeSet<&str> = nl
        .rules
        .length_groups
        .iter()
        .map(|g| g.group.name.as_str())
        .collect();
    for lg in &nl.rules.length_groups {
        if let Some(existing) = board_length_group(board, &lg.group.name) {
            if !origins.length_groups.contains(&lg.group.name) {
                continue;
            }
            if existing != *lg {
                changes.push(Change {
                    id: ChangeId(format!("rule:group:{}", lg.group.name)),
                    kind: ChangeKind::ImportLengthGroup {
                        name: lg.group.name.clone(),
                        old: Some(Box::new(existing)),
                        new: Some(Box::new(lg.clone())),
                    },
                    included: true,
                });
            }
        } else {
            changes.push(Change {
                id: ChangeId(format!("rule:group:{}", lg.group.name)),
                kind: ChangeKind::ImportLengthGroup {
                    name: lg.group.name.clone(),
                    old: None,
                    new: Some(Box::new(lg.clone())),
                },
                included: true,
            });
        }
    }
    for name in &origins.length_groups {
        if !nl_lg_names.contains(name.as_str())
            && let Some(existing) = board_length_group(board, name)
        {
            changes.push(Change {
                id: ChangeId(format!("rule:group:{name}")),
                kind: ChangeKind::ImportLengthGroup {
                    name: name.clone(),
                    old: Some(Box::new(existing)),
                    new: None,
                },
                included: true,
            });
        }
    }

    changes
}

/// Apply all included rule changes to `classes`/`net_to_class` and push `Op`s onto `group`.
/// Returns `true` if `classes` or `net_to_class` was modified.
pub fn apply_rule_changes(
    board: &Board,
    changes: &[Change],
    classes: &mut Vec<NetClass>,
    net_to_class: &mut HashMap<String, Vec<usize>>,
    group: &mut Vec<Op>,
) -> bool {
    let orig_origins = SchematicRuleOrigins::from_board(board);
    let mut origins = orig_origins.clone();
    let mut nc_touched = false;

    // 1. Net classes
    for c in changes.iter().filter(|c| c.included) {
        if let ChangeKind::ImportNetClass { name, new, nets, .. } = &c.kind {
            nc_touched = true;
            match new {
                Some(nc) => {
                    origins.netclasses.insert(name.clone());
                    let ci = if let Some(i) = classes.iter().position(|x| x.name == *name) {
                        classes[i] = (**nc).clone();
                        i
                    } else {
                        classes.push((**nc).clone());
                        classes.len() - 1
                    };
                    let new_nets_set: BTreeSet<String> = nets.iter().cloned().collect();
                    if let Some(prev_nets) = origins.netclass_nets.get(name) {
                        for old_net in prev_nets {
                            if !new_nets_set.contains(old_net)
                                && let Some(idxs) = net_to_class.get_mut(old_net)
                            {
                                idxs.retain(|&i| i != ci);
                            }
                        }
                        net_to_class.retain(|_, v| !v.is_empty());
                    }
                    for n in nets {
                        let entry = net_to_class.entry(n.clone()).or_default();
                        if !entry.contains(&ci) {
                            entry.insert(0, ci);
                        }
                    }
                    if new_nets_set.is_empty() {
                        origins.netclass_nets.remove(name);
                    } else {
                        origins.netclass_nets.insert(name.clone(), new_nets_set);
                    }
                }
                None => {
                    origins.netclasses.remove(name);
                    origins.netclass_nets.remove(name);
                    if let Some(removed_idx) = classes.iter().position(|x| x.name == *name) {
                        classes.remove(removed_idx);
                        for idxs in net_to_class.values_mut() {
                            idxs.retain(|&i| i != removed_idx);
                            for i in idxs.iter_mut() {
                                if *i > removed_idx {
                                    *i -= 1;
                                }
                            }
                        }
                        net_to_class.retain(|_, v| !v.is_empty());
                    }
                }
            }
        }
    }

    // 2. Differential pairs
    let mut diff_pairs = board.diff_pairs.clone();
    let mut dp_touched = false;
    for c in changes.iter().filter(|c| c.included) {
        if let ChangeKind::ImportDiffPair { name, new, .. } = &c.kind {
            dp_touched = true;
            match new {
                Some(dp) => {
                    origins.diff_pairs.insert(name.clone());
                    if let Some(slot) = diff_pairs.iter_mut().find(|p| p.name == *name) {
                        *slot = dp.clone();
                    } else {
                        diff_pairs.push(dp.clone());
                    }
                }
                None => {
                    origins.diff_pairs.remove(name);
                    diff_pairs.retain(|p| p.name != *name);
                }
            }
        }
    }
    if dp_touched {
        group.push(Op::SetPairs {
            diff_pairs,
            pin_pairs: board.pin_pairs.clone(),
        });
    }

    // 3. Rule directives
    let mut dir_touched = false;
    let mut dir_ops: BTreeMap<String, Option<Vec<Rule>>> = BTreeMap::new();
    let mut dir_order: Vec<String> = Vec::new();
    for c in changes.iter().filter(|c| c.included) {
        if let ChangeKind::ImportRuleDirective { name, new_text, .. } = &c.kind {
            dir_touched = true;
            if !dir_ops.contains_key(name) {
                dir_order.push(name.clone());
            }
            match new_text {
                Some(txt) => {
                    origins.directives.insert(name.clone());
                    let parsed = RuleSet::parse(txt);
                    dir_ops.insert(name.clone(), Some(parsed.0));
                }
                None => {
                    origins.directives.remove(name);
                    dir_ops.insert(name.clone(), None);
                }
            }
        }
    }
    if dir_touched {
        let mut rs = RuleSet::parse(&board.custom_rules);
        let mut new_rules = Vec::with_capacity(rs.0.len() + dir_ops.len());
        let mut replaced: BTreeSet<String> = BTreeSet::new();
        for r in rs.0 {
            match dir_ops.get(&r.name) {
                Some(Some(replacements)) => {
                    if replaced.insert(r.name.clone()) {
                        new_rules.extend(replacements.iter().cloned());
                    }
                }
                Some(None) => {
                    replaced.insert(r.name.clone());
                }
                None => new_rules.push(r),
            }
        }
        for name in dir_order {
            if !replaced.contains(&name)
                && let Some(Some(additions)) = dir_ops.get(&name)
            {
                new_rules.extend(additions.iter().cloned());
            }
        }
        rs.0 = new_rules;
        let new_custom = if rs.0.is_empty() {
            String::new()
        } else {
            write_rules(&rs)
        };
        group.push(Op::SetSetting {
            path: "rules.custom_text".into(),
            value: Value::Str(new_custom),
        });
    }

    // 4. Length groups
    let mut net_groups: NetGroups = board.net_groups.clone();
    let mut lg_touched = false;
    for c in changes.iter().filter(|c| c.included) {
        if let ChangeKind::ImportLengthGroup { name, new, .. } = &c.kind {
            lg_touched = true;
            net_groups.groups.retain(|g| g.name != *name);
            net_groups.matched.retain(|m| m.group != *name);
            match new {
                Some(lg) => {
                    origins.length_groups.insert(name.clone());
                    net_groups.groups.push(lg.group.clone());
                    if let Some(m) = &lg.matched {
                        net_groups.matched.push(m.clone());
                    }
                }
                None => {
                    origins.length_groups.remove(name);
                }
            }
        }
    }
    if lg_touched {
        group.push(Op::SetNetGroups(net_groups));
    }

    if origins != orig_origins {
        group.push(Op::SetSetting {
            path: "rules.schematic_origins".into(),
            value: Value::Str(origins.to_json()),
        });
    }

    nc_touched
}

/// Kind of rule compared in [`RuleDiff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleDiffKind {
    NetClass,
    DiffPair,
    Directive,
    LengthGroup,
}

impl RuleDiffKind {
    pub fn label(self) -> &'static str {
        match self {
            RuleDiffKind::NetClass => "netclass",
            RuleDiffKind::DiffPair => "diffpair",
            RuleDiffKind::Directive => "directive",
            RuleDiffKind::LengthGroup => "length_group",
        }
    }
}

/// One entry in a [`RuleDiff`] report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDiffEntry {
    pub kind: RuleDiffKind,
    pub name: String,
    pub netlist_value: Option<String>,
    pub board_value: Option<String>,
}

/// Three-category difference report between rules in a netlist and rules on a board (REQ_RUL_026).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleDiff {
    pub only_in_netlist: Vec<RuleDiffEntry>,
    pub only_on_board: Vec<RuleDiffEntry>,
    pub different_value: Vec<RuleDiffEntry>,
}

impl RuleDiff {
    pub fn is_empty(&self) -> bool {
        self.only_in_netlist.is_empty()
            && self.only_on_board.is_empty()
            && self.different_value.is_empty()
    }

    pub fn format(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("only in netlist ({}):\n", self.only_in_netlist.len()));
        for e in &self.only_in_netlist {
            let val = e.netlist_value.as_deref().unwrap_or("");
            out.push_str(&format!("  [{}] {}: {val}\n", e.kind.label(), e.name));
        }
        out.push_str(&format!("only on board ({}):\n", self.only_on_board.len()));
        for e in &self.only_on_board {
            let val = e.board_value.as_deref().unwrap_or("");
            out.push_str(&format!("  [{}] {}: {val}\n", e.kind.label(), e.name));
        }
        out.push_str(&format!("different value ({}):", self.different_value.len()));
        for e in &self.different_value {
            let nv = e.netlist_value.as_deref().unwrap_or("");
            let bv = e.board_value.as_deref().unwrap_or("");
            out.push_str(&format!(
                "\n  [{}] {}: netlist=({nv}) board=({bv})",
                e.kind.label(),
                e.name
            ));
        }
        out
    }
}

fn fmt_netclass(c: &NetClass) -> String {
    format!(
        "clearance={:?} width={:?} via={:?}/{:?} patterns={:?}",
        c.clearance, c.track_width, c.via_diameter, c.via_drill, c.patterns
    )
}

fn fmt_diffpair(p: &DiffPair) -> String {
    format!("{}/{}", p.positive, p.negative)
}

fn fmt_rule(r: &Rule) -> String {
    format!("{:?} {:?} enabled={}", r.kind, r.values, r.enabled)
}

fn fmt_length_group(g: &NetlistLengthGroup) -> String {
    format!("members={:?} matched={:?}", g.group.members, g.matched)
}

/// Compare the rules carried in `nl` against the rules on `board` in three categories.
pub fn rule_diff(board: &Board, nl: &Netlist) -> RuleDiff {
    let mut diff = RuleDiff::default();

    // 1. Net classes (skip implicit Default unless explicitly in netlist).
    let nl_ncs: BTreeMap<&str, &NetClass> =
        nl.rules.netclasses.iter().map(|c| (c.name.as_str(), c)).collect();
    let bd_ncs: BTreeMap<&str, &NetClass> = board
        .rules
        .netclasses()
        .iter()
        .filter(|c| c.name != "Default" || nl_ncs.contains_key("Default"))
        .map(|c| (c.name.as_str(), c))
        .collect();
    for (&name, &nc) in &nl_ncs {
        match bd_ncs.get(name) {
            None => diff.only_in_netlist.push(RuleDiffEntry {
                kind: RuleDiffKind::NetClass,
                name: name.to_owned(),
                netlist_value: Some(fmt_netclass(nc)),
                board_value: None,
            }),
            Some(&bc) if bc != nc => diff.different_value.push(RuleDiffEntry {
                kind: RuleDiffKind::NetClass,
                name: name.to_owned(),
                netlist_value: Some(fmt_netclass(nc)),
                board_value: Some(fmt_netclass(bc)),
            }),
            _ => {}
        }
    }
    for (&name, &bc) in &bd_ncs {
        if !nl_ncs.contains_key(name) {
            diff.only_on_board.push(RuleDiffEntry {
                kind: RuleDiffKind::NetClass,
                name: name.to_owned(),
                netlist_value: None,
                board_value: Some(fmt_netclass(bc)),
            });
        }
    }

    // 2. Differential pairs.
    let nl_dps: BTreeMap<&str, &DiffPair> =
        nl.rules.diff_pairs.iter().map(|p| (p.name.as_str(), p)).collect();
    let bd_dps: BTreeMap<&str, &DiffPair> =
        board.diff_pairs.iter().map(|p| (p.name.as_str(), p)).collect();
    for (&name, &np) in &nl_dps {
        match bd_dps.get(name) {
            None => diff.only_in_netlist.push(RuleDiffEntry {
                kind: RuleDiffKind::DiffPair,
                name: name.to_owned(),
                netlist_value: Some(fmt_diffpair(np)),
                board_value: None,
            }),
            Some(&bp) if bp != np => diff.different_value.push(RuleDiffEntry {
                kind: RuleDiffKind::DiffPair,
                name: name.to_owned(),
                netlist_value: Some(fmt_diffpair(np)),
                board_value: Some(fmt_diffpair(bp)),
            }),
            _ => {}
        }
    }
    for (&name, &bp) in &bd_dps {
        if !nl_dps.contains_key(name) {
            diff.only_on_board.push(RuleDiffEntry {
                kind: RuleDiffKind::DiffPair,
                name: name.to_owned(),
                netlist_value: None,
                board_value: Some(fmt_diffpair(bp)),
            });
        }
    }

    // 3. Rule directives.
    let board_rules = RuleSet::parse(&board.custom_rules);
    let nl_dirs: BTreeMap<&str, &Rule> =
        nl.rules.directives.iter().map(|r| (r.name.as_str(), r)).collect();
    let bd_dirs: BTreeMap<&str, &Rule> =
        board_rules.iter().map(|r| (r.name.as_str(), r)).collect();
    for (&name, &nr) in &nl_dirs {
        match bd_dirs.get(name) {
            None => diff.only_in_netlist.push(RuleDiffEntry {
                kind: RuleDiffKind::Directive,
                name: name.to_owned(),
                netlist_value: Some(fmt_rule(nr)),
                board_value: None,
            }),
            Some(&br) if !same_rule(nr, br) => diff.different_value.push(RuleDiffEntry {
                kind: RuleDiffKind::Directive,
                name: name.to_owned(),
                netlist_value: Some(fmt_rule(nr)),
                board_value: Some(fmt_rule(br)),
            }),
            _ => {}
        }
    }
    for (&name, &br) in &bd_dirs {
        if !nl_dirs.contains_key(name) {
            diff.only_on_board.push(RuleDiffEntry {
                kind: RuleDiffKind::Directive,
                name: name.to_owned(),
                netlist_value: None,
                board_value: Some(fmt_rule(br)),
            });
        }
    }

    // 4. Length groups.
    let nl_lgs: BTreeMap<&str, &NetlistLengthGroup> = nl
        .rules
        .length_groups
        .iter()
        .map(|g| (g.group.name.as_str(), g))
        .collect();
    let mut bd_lgs: BTreeMap<String, NetlistLengthGroup> = BTreeMap::new();
    for g in &board.net_groups.groups {
        if let Some(lg) = board_length_group(board, &g.name) {
            bd_lgs.insert(g.name.clone(), lg);
        }
    }
    for (&name, &ng) in &nl_lgs {
        match bd_lgs.get(name) {
            None => diff.only_in_netlist.push(RuleDiffEntry {
                kind: RuleDiffKind::LengthGroup,
                name: name.to_owned(),
                netlist_value: Some(fmt_length_group(ng)),
                board_value: None,
            }),
            Some(bg) if bg != ng => diff.different_value.push(RuleDiffEntry {
                kind: RuleDiffKind::LengthGroup,
                name: name.to_owned(),
                netlist_value: Some(fmt_length_group(ng)),
                board_value: Some(fmt_length_group(bg)),
            }),
            _ => {}
        }
    }
    for (name, bg) in &bd_lgs {
        if !nl_lgs.contains_key(name.as_str()) {
            diff.only_on_board.push(RuleDiffEntry {
                kind: RuleDiffKind::LengthGroup,
                name: name.clone(),
                netlist_value: None,
                board_value: Some(fmt_length_group(bg)),
            });
        }
    }

    diff
}
