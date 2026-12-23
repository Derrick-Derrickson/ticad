//! Planning and applying netlist updates (`plan_update`, `Eco::apply`).

use crate::structure::{footprint_node, FootprintLibs, NetComp, Netlist};
use crate::{Engine, R};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::PathBuf;
use ticad_core::ops::ItemRef;
use ticad_core::{Op, Snapshot};
use ticad_model::*;
use ticad_project::Project;
use ticad_sexpr::Sexpr;

/// Stable identifier for a single planned ECO change.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChangeId(pub String);

impl fmt::Display for ChangeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub use crate::eco::options::{MatchBy, PlanOptions};

/// Typed engineering change in an [`Eco`].
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeKind {
    AddFootprint {
        reference: String,
        lib_id: String,
        footprint: Box<Footprint>,
    },
    RemoveFootprint {
        uuid: String,
        reference: String,
    },
    ReplaceFootprint {
        uuid: String,
        reference: String,
        old_lib_id: String,
        new_lib_id: String,
        footprint: Box<Footprint>,
    },
    ChangeReference {
        uuid: String,
        old_ref: String,
        new_ref: String,
    },
    ChangeValue {
        uuid: String,
        reference: String,
        old_value: String,
        new_value: String,
    },
    ChangeField {
        uuid: String,
        reference: String,
        name: String,
        old_value: Option<String>,
        new_value: String,
    },
    RemoveField {
        uuid: String,
        reference: String,
        name: String,
        old_value: String,
    },
    TransferGroup {
        footprint_uuid: String,
        reference: String,
        group_name: String,
    },
    ApplyDesignBlockLayout {
        uuid: String,
        reference: String,
        block_name: String,
        pos: Point,
        angle: f64,
        layer: Option<LayerId>,
    },
    LinkSymbolPath {
        uuid: String,
        reference: String,
        symbol_path: String,
    },
    ChangeNet {
        uuid: String,
        reference: String,
        pad: String,
        old_net: String,
        new_net: String,
    },
    ChangePinInfo {
        uuid: String,
        reference: String,
        pad_index: usize,
        pad: String,
        function: Option<String>,
        pin_type: Option<String>,
    },
    ChangeNetClass {
        net: String,
        old_class: Option<String>,
        new_class: String,
    },
    ImportNetClass {
        name: String,
        old: Option<Box<NetClass>>,
        new: Option<Box<NetClass>>,
        nets: Vec<String>,
    },
    ImportDiffPair {
        name: String,
        old: Option<ticad_model::diffpair::DiffPair>,
        new: Option<ticad_model::diffpair::DiffPair>,
    },
    ImportRuleDirective {
        name: String,
        old_text: Option<String>,
        new_text: Option<String>,
    },
    ImportLengthGroup {
        name: String,
        old: Option<Box<crate::eco::rules::NetlistLengthGroup>>,
        new: Option<Box<crate::eco::rules::NetlistLengthGroup>>,
    },
}

/// One item in an [`Eco`] change list.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: ChangeId,
    pub kind: ChangeKind,
    pub included: bool,
}

impl Change {
    /// Human-readable one-line description of this change.
    pub fn describe(&self) -> String {
        match &self.kind {
            ChangeKind::AddFootprint { reference, lib_id, .. } => {
                format!("add footprint {reference} ({lib_id})")
            }
            ChangeKind::RemoveFootprint { reference, .. } => {
                format!("remove footprint {reference}")
            }
            ChangeKind::ReplaceFootprint { reference, old_lib_id, new_lib_id, .. } => {
                format!("replace footprint {reference}: {old_lib_id} -> {new_lib_id}")
            }
            ChangeKind::ChangeReference { old_ref, new_ref, .. } => {
                format!("rename reference {old_ref} -> {new_ref}")
            }
            ChangeKind::ChangeValue { reference, old_value, new_value, .. } => {
                format!("change value {reference}: \"{old_value}\" -> \"{new_value}\"")
            }
            ChangeKind::ChangeField { reference, name, old_value, new_value, .. } => {
                let old = old_value.as_deref().unwrap_or("");
                format!("change field {reference}.{name}: \"{old}\" -> \"{new_value}\"")
            }
            ChangeKind::RemoveField { reference, name, old_value, .. } => {
                format!("remove field {reference}.{name} (was \"{old_value}\")")
            }
            ChangeKind::TransferGroup { reference, group_name, .. } => {
                format!("add {reference} to group \"{group_name}\"")
            }
            ChangeKind::ApplyDesignBlockLayout { reference, block_name, pos, angle, .. } => {
                format!(
                    "apply design block \"{block_name}\" layout to {reference} at ({:.2}, {:.2}) angle {angle:.1}",
                    pos.x as f64 / 1_000_000.0,
                    pos.y as f64 / 1_000_000.0,
                )
            }
            ChangeKind::LinkSymbolPath { reference, symbol_path, .. } => {
                format!("link symbol path {reference} -> {symbol_path}")
            }
            ChangeKind::ChangeNet { reference, pad, old_net, new_net, .. } => {
                if new_net.is_empty() {
                    format!("clear net {reference}.{pad} (was \"{old_net}\")")
                } else {
                    format!("set net {reference}.{pad}: \"{old_net}\" -> \"{new_net}\"")
                }
            }
            ChangeKind::ChangePinInfo { reference, pad, function, pin_type, .. } => {
                format!(
                    "set pin {reference}.{pad}: function={} type={}",
                    function.as_deref().unwrap_or("-"),
                    pin_type.as_deref().unwrap_or("-"),
                )
            }
            ChangeKind::ChangeNetClass { net, old_class, new_class } => {
                format!(
                    "set netclass \"{net}\": {} -> {new_class}",
                    old_class.as_deref().unwrap_or("Default"),
                )
            }
            ChangeKind::ImportNetClass { name, old, new, .. } => match (old, new) {
                (None, Some(_)) => format!("add netclass \"{name}\""),
                (Some(_), Some(_)) => format!("update netclass \"{name}\""),
                (Some(_), None) => format!("remove netclass \"{name}\""),
                (None, None) => format!("netclass \"{name}\""),
            },
            ChangeKind::ImportDiffPair { name, old, new } => match (old, new) {
                (None, Some(dp)) => format!("add diffpair \"{name}\" ({}/{})", dp.positive, dp.negative),
                (Some(_), Some(dp)) => format!("update diffpair \"{name}\" ({}/{})", dp.positive, dp.negative),
                (Some(_), None) => format!("remove diffpair \"{name}\""),
                (None, None) => format!("diffpair \"{name}\""),
            },
            ChangeKind::ImportRuleDirective { name, old_text, new_text } => match (old_text, new_text) {
                (None, Some(_)) => format!("add rule directive \"{name}\""),
                (Some(_), Some(_)) => format!("update rule directive \"{name}\""),
                (Some(_), None) => format!("remove rule directive \"{name}\""),
                (None, None) => format!("rule directive \"{name}\""),
            },
            ChangeKind::ImportLengthGroup { name, old, new } => match (old, new) {
                (None, Some(_)) => format!("add length group \"{name}\""),
                (Some(_), Some(_)) => format!("update length group \"{name}\""),
                (Some(_), None) => format!("remove length group \"{name}\""),
                (None, None) => format!("length group \"{name}\""),
            },
        }
    }
}

/// Planned Engineering Change Order: plain data produced by [`plan_update`] without modifying
/// the board, inspectable by panels, `tl`, and MCP, and applied in one commit by [`Eco::apply`].
#[derive(Debug, Clone, PartialEq)]
pub struct Eco {
    pub base_rev: u64,
    pub changes: Vec<Change>,
    pub comp_count: usize,
    pub pin_count: usize,
    pub dup_refs: Vec<String>,
    pub not_found: Vec<String>,
    pub not_added_count: usize,
    pub pins_without_pad: Vec<String>,
    pub unused_pads: Vec<String>,
    pub fp_mismatch: Vec<String>,
    pub extra: Vec<String>,
    pub source_text: String,
    pub source_path: Option<PathBuf>,
    pub override_locks: bool,
    pub options: PlanOptions,
}

impl Eco {
    /// Include or exclude a change by its stable ID. Returns `true` if the ID was found.
    /// Excluding a change also excludes changes that depend on it.
    pub fn set_included(&mut self, id: &ChangeId, included: bool) -> bool {
        if let Some(c) = self.changes.iter_mut().find(|c| &c.id == id) {
            c.included = included;
            if !included {
                self.propagate_exclusions();
            }
            true
        } else {
            false
        }
    }

    /// Exclude all changes whose ID string is in `ids`, along with any dependent changes.
    pub fn exclude(&mut self, ids: &[&str]) {
        for c in &mut self.changes {
            if ids.iter().any(|id| *id == c.id.0) {
                c.included = false;
            }
        }
        self.propagate_exclusions();
    }

    fn propagate_exclusions(&mut self) {
        let mut excluded_add_uuids: BTreeSet<String> = BTreeSet::new();
        let mut excluded_replace_uuids: BTreeSet<String> = BTreeSet::new();
        let mut excluded_new_netclasses: BTreeSet<String> = BTreeSet::new();
        for c in &self.changes {
            if c.included {
                continue;
            }
            match &c.kind {
                ChangeKind::AddFootprint { footprint, .. } => {
                    excluded_add_uuids.insert(footprint.uuid.clone());
                }
                ChangeKind::ReplaceFootprint { uuid, .. } => {
                    excluded_replace_uuids.insert(uuid.clone());
                }
                ChangeKind::ImportNetClass { name, old: None, new: Some(_), .. } => {
                    excluded_new_netclasses.insert(name.clone());
                }
                _ => {}
            }
        }
        for c in &mut self.changes {
            if !c.included {
                continue;
            }
            let dep_excluded = match &c.kind {
                ChangeKind::ChangeReference { uuid, .. }
                | ChangeKind::ChangeValue { uuid, .. }
                | ChangeKind::ChangeField { uuid, .. }
                | ChangeKind::RemoveField { uuid, .. }
                | ChangeKind::LinkSymbolPath { uuid, .. } => excluded_add_uuids.contains(uuid),
                ChangeKind::ChangeNet { uuid, .. }
                | ChangeKind::ChangePinInfo { uuid, .. }
                | ChangeKind::ApplyDesignBlockLayout { uuid, .. } => {
                    excluded_add_uuids.contains(uuid) || excluded_replace_uuids.contains(uuid)
                }
                ChangeKind::TransferGroup { footprint_uuid, .. } => excluded_add_uuids.contains(footprint_uuid),
                ChangeKind::ChangeNetClass { new_class, .. } => excluded_new_netclasses.contains(new_class),
                _ => false,
            };
            if dep_excluded {
                c.included = false;
            }
        }
    }

    /// Plain-text summary of the planned changes and diagnostics (used by `netlist.plan`).
    pub fn summary(&self) -> String {
        let mut o = String::new();
        let included = self.changes.iter().filter(|c| c.included).count();
        let _ = writeln_s(
            &mut o,
            format!(
                "netlist plan: {} components, {} pin assignments; {} planned change(s) ({included} included)",
                self.comp_count,
                self.pin_count,
                self.changes.len()
            ),
        );
        for c in &self.changes {
            let mark = if c.included { "[x]" } else { "[ ]" };
            let _ = writeln_s(&mut o, format!("  {mark} {}  {}", c.id, c.describe()));
        }
        append_diagnostics(
            &mut o,
            &self.dup_refs,
            &self.not_found,
            self.not_added_count,
            &self.pins_without_pad,
            &self.unused_pads,
            &self.fp_mismatch,
            &self.extra,
        );
        o.trim_end().to_owned()
    }

    /// Apply all included changes to `engine` in a single commit (one undo step).
    pub fn apply(&self, engine: &mut Engine) -> R<String> {
        self.apply_with_placed(engine, &BTreeSet::new())
    }

    /// Apply all included changes, treating UUIDs in `already_placed` as already positioned.
    pub(crate) fn apply_with_placed(
        &self,
        engine: &mut Engine,
        already_placed: &BTreeSet<String>,
    ) -> R<String> {
        let current_rev = engine.snapshot()?.rev;
        if current_rev != self.base_rev {
            return Err(crate::EngineError(format!(
                "board changed since netlist plan (planned at rev {}, now rev {current_rev}); run netlist.plan again",
                self.base_rev
            )));
        }
        let board = engine.board()?.clone();
        let mut group: Vec<Op> = Vec::new();

        // Track footprint replacements/mutations by uuid so Reference/Value/Fields/SymbolPath
        // combine into one Op::Replace per footprint.
        let mut fp_edits: BTreeMap<String, Footprint> = BTreeMap::new();
        let mut renamed_refs: BTreeMap<String, String> = BTreeMap::new();
        let mut skip_uuids: BTreeSet<String> = BTreeSet::new();

        for c in &self.changes {
            match &c.kind {
                ChangeKind::AddFootprint { footprint, .. } if !c.included => {
                    skip_uuids.insert(footprint.uuid.clone());
                }
                ChangeKind::RemoveFootprint { uuid, .. } if c.included => {
                    skip_uuids.insert(uuid.clone());
                }
                ChangeKind::ChangeReference { uuid, new_ref, .. } if c.included => {
                    renamed_refs.insert(uuid.clone(), new_ref.clone());
                }
                _ => {}
            }
        }

        let mut added_fps_map: BTreeMap<String, usize> = BTreeMap::new();
        let mut added_never_moved: BTreeSet<String> = BTreeSet::new();
        for c in self.changes.iter().filter(|c| c.included) {
            match &c.kind {
                ChangeKind::AddFootprint { footprint, .. } => {
                    added_fps_map.insert(footprint.uuid.clone(), group.len());
                    if !already_placed.contains(&footprint.uuid) {
                        added_never_moved.insert(footprint.uuid.clone());
                    }
                    group.push(Op::Add(Item::Footprint((**footprint).clone())));
                }
                ChangeKind::RemoveFootprint { uuid, .. } => {
                    group.push(Op::Remove(ItemRef::new(ItemKind::Footprint, uuid.clone())));
                }
                ChangeKind::ReplaceFootprint { uuid, footprint, .. } => {
                    group.push(Op::Remove(ItemRef::new(ItemKind::Footprint, uuid.clone())));
                    added_fps_map.insert(uuid.clone(), group.len());
                    group.push(Op::Add(Item::Footprint((**footprint).clone())));
                }
                ChangeKind::ChangeReference { uuid, new_ref, .. } if !skip_uuids.contains(uuid) => {
                    if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        fp.reference = new_ref.clone();
                    }
                }
                ChangeKind::ChangeValue { uuid, new_value, .. } if !skip_uuids.contains(uuid) => {
                    if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        fp.value = new_value.clone();
                    }
                }
                ChangeKind::ChangeField { uuid, name, new_value, .. } if !skip_uuids.contains(uuid) => {
                    if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        fp.set_prop(name, new_value);
                    }
                }
                ChangeKind::RemoveField { uuid, name, .. } if !skip_uuids.contains(uuid) => {
                    if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        fp.remove_prop(name);
                    }
                }
                ChangeKind::LinkSymbolPath { uuid, symbol_path, .. } if !skip_uuids.contains(uuid) => {
                    if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        fp.set_symbol_path(symbol_path);
                    }
                }
                ChangeKind::ApplyDesignBlockLayout { uuid, pos, angle, layer, .. }
                    if !skip_uuids.contains(uuid) =>
                {
                    added_never_moved.remove(uuid);
                    if let Some(&idx) = added_fps_map.get(uuid)
                        && let Some(Op::Add(Item::Footprint(fp))) = group.get_mut(idx)
                    {
                        ticad_core::ops::place_footprint_in_place(fp, *pos, *angle);
                        if let Some(l) = layer {
                            fp.layer = *l;
                        }
                    } else if let Some(fp) = edit_fp(&board, &mut fp_edits, uuid) {
                        ticad_core::ops::place_footprint_in_place(fp, *pos, *angle);
                        if let Some(l) = layer {
                            fp.layer = *l;
                        }
                    }
                }
                _ => {}
            }
        }

        for fp in fp_edits.into_values() {
            group.push(Op::Replace(Item::Footprint(fp)));
        }
        if !added_never_moved.is_empty() {
            let refs: Vec<&str> = added_never_moved.iter().map(String::as_str).collect();
            if let Some(op) = crate::place_auto::unplaced::mark_never_moved_op(&board, &refs) {
                group.push(op);
            }
        }

        // Transfer schematic groups into board groups.
        let mut group_edits: BTreeMap<String, ticad_model::group::Group> = BTreeMap::new();
        let mut new_groups: BTreeMap<String, ticad_model::group::Group> = BTreeMap::new();
        for c in self.changes.iter().filter(|c| c.included) {
            if let ChangeKind::TransferGroup { footprint_uuid, group_name, .. } = &c.kind
                && !skip_uuids.contains(footprint_uuid)
            {
                // Remove from any other existing group first to preserve the forest invariant.
                for g in board.groups.iter() {
                    if g.name != *group_name && g.members.contains(footprint_uuid) {
                        let ge = group_edits.entry(g.uuid.clone()).or_insert_with(|| g.clone());
                        ge.members.retain(|m| m != footprint_uuid);
                    }
                }
                if let Some(existing) = board.groups.iter().find(|g| g.name == *group_name) {
                    let ge = group_edits
                        .entry(existing.uuid.clone())
                        .or_insert_with(|| existing.clone());
                    if !ge.members.contains(footprint_uuid) {
                        ge.members.push(footprint_uuid.clone());
                    }
                } else {
                    let ng = new_groups.entry(group_name.clone()).or_insert_with(|| {
                        ticad_model::group::Group {
                            name: group_name.clone(),
                            uuid: ticad_core::new_uuid(),
                            members: Vec::new(),
                        }
                    });
                    if !ng.members.contains(footprint_uuid) {
                        ng.members.push(footprint_uuid.clone());
                    }
                }
            }
        }
        for g in group_edits.into_values() {
            group.push(Op::Replace(Item::Group(g)));
        }
        for g in new_groups.into_values() {
            group.push(Op::Add(Item::Group(g)));
        }

        // Pad pin-info and pad-net ops use the footprint's post-rename reference if renamed,
        // or the board's current reference if ChangeReference was excluded.
        let board_ref = |uuid: &str| -> Option<String> {
            board.footprints.iter().find(|f| f.uuid == uuid).map(|f| f.reference.clone())
        };
        let mut net_ops: Vec<Op> = Vec::new();
        for c in self.changes.iter().filter(|c| c.included) {
            match &c.kind {
                ChangeKind::ChangePinInfo { uuid, reference, pad_index, function, pin_type, .. }
                    if !skip_uuids.contains(uuid) =>
                {
                    let eff_ref = renamed_refs
                        .get(uuid)
                        .cloned()
                        .or_else(|| board_ref(uuid))
                        .unwrap_or_else(|| reference.clone());
                    net_ops.push(Op::SetPadPinAt {
                        reference: eff_ref,
                        index: *pad_index,
                        function: function.clone(),
                        pin_type: pin_type.clone(),
                    });
                }
                ChangeKind::ChangeNet { uuid, reference, pad, new_net, .. } if !skip_uuids.contains(uuid) => {
                    let eff_ref = renamed_refs
                        .get(uuid)
                        .cloned()
                        .or_else(|| board_ref(uuid))
                        .unwrap_or_else(|| reference.clone());
                    net_ops.push(Op::SetPadNet {
                        reference: eff_ref,
                        pad: pad.clone(),
                        net: new_net.clone(),
                    });
                }
                _ => {}
            }
        }
        group.extend(net_ops);

        // Rule definitions (netclasses, diffpairs, directives, length groups) and net class
        // assignments, batched into single Ops.
        let mut classes: Vec<NetClass> = board.rules.netclasses().to_vec();
        let mut net_to_class: HashMap<String, Vec<usize>> = board.rules.net_to_class().clone();
        let mut nc_touched = crate::eco::rules::apply_rule_changes(
            &board,
            &self.changes,
            &mut classes,
            &mut net_to_class,
            &mut group,
        );

        let nc_changes: Vec<(&str, &str)> = self
            .changes
            .iter()
            .filter(|c| c.included)
            .filter_map(|c| match &c.kind {
                ChangeKind::ChangeNetClass { net, new_class, .. }
                    if new_class != "Default" && !new_class.is_empty() =>
                {
                    Some((net.as_str(), new_class.as_str()))
                }
                _ => None,
            })
            .collect();
        if !nc_changes.is_empty() {
            nc_touched = true;
            for (net, cls_name) in nc_changes {
                let ci = match classes.iter().position(|c| c.name == cls_name) {
                    Some(i) => i,
                    None => {
                        classes.push(NetClass {
                            name: cls_name.to_owned(),
                            clearance: None,
                            track_width: None,
                            via_diameter: None,
                            via_drill: None,
                            diff_pair_gap: None,
                            microvia_diameter: None,
                            microvia_drill: None,
                            diff_pair_width: None,
                            diff_pair_via_gap: None,
                            priority: None,
                            patterns: Vec::new(),
                        });
                        classes.len() - 1
                    }
                };
                let entry = net_to_class.entry(net.to_owned()).or_default();
                if !entry.contains(&ci) {
                    entry.insert(0, ci);
                }
            }
        }
        if nc_touched {
            group.push(Op::SetNetclasses { classes, net_to_class });
        }

        let touched = !group.is_empty();
        if self.override_locks {
            engine.apply_with_lock_override(group)?;
        } else {
            engine.apply(group)?;
        }
        if touched {
            engine.scene = None;
            engine.route = None;
            engine.pair_route = None;
            engine.invalidate_drc();
            if let Ok(s) = engine.s()
                && let Some(entry_id) = s.entries().into_iter().rfind(|e| e.applied).map(|e| e.id)
            {
                engine.eco_undo_meta.insert(entry_id, crate::eco::record::meta_for(self));
            }
        }

        // Keep the last imported netlist with the project under a ticad-owned filename, and
        // append the ECO record to the project's ECO log beside the board.
        // Do not fail after the board commit has succeeded (e.g. a read-only corpus folder);
        // report a warning line instead.
        let mut save_warnings: Vec<String> = Vec::new();
        if let Ok(s) = engine.s()
            && let Some(bp) = s.path.as_deref()
            && let Ok(proj) = Project::open_lenient(bp)
        {
            if !self.source_text.is_empty()
                && let Err(e) = proj.save_last_netlist(&self.source_text)
            {
                save_warnings.push(format!("  WARNING: could not save last netlist: {e}"));
            }
            let ts = engine.eco_now_ms();
            if let Err(e) = crate::eco::record::append_apply_record(self, &proj, ts) {
                save_warnings.push(format!("  WARNING: could not append ECO log: {e}"));
            }
        }

        let mut report = self.format_apply_report(engine);
        for w in save_warnings {
            report.push('\n');
            report.push_str(&w);
        }
        Ok(report)
    }

    fn format_apply_report(&self, engine: &Engine) -> String {
        let mut o = String::new();
        let added: Vec<String> = self
            .changes
            .iter()
            .filter(|c| c.included)
            .filter_map(|c| match &c.kind {
                ChangeKind::AddFootprint { reference, .. } => Some(reference.clone()),
                _ => None,
            })
            .collect();
        let cleared: Vec<String> = self
            .changes
            .iter()
            .filter(|c| c.included)
            .filter_map(|c| match &c.kind {
                ChangeKind::ChangeNet { reference, pad, old_net, new_net, .. } if new_net.is_empty() => {
                    Some(format!("{reference}.{pad} (was {old_net})"))
                }
                _ => None,
            })
            .collect();
        let n_nets = self
            .changes
            .iter()
            .filter(|c| c.included && matches!(c.kind, ChangeKind::ChangeNet { .. }))
            .count();
        let n_pins = self
            .changes
            .iter()
            .filter(|c| c.included && matches!(c.kind, ChangeKind::ChangePinInfo { .. }))
            .count();
        let fields_updated: usize = self
            .changes
            .iter()
            .filter(|c| c.included && matches!(c.kind, ChangeKind::ChangeField { .. }))
            .filter_map(|c| match &c.kind {
                ChangeKind::ChangeField { uuid, .. } => Some(uuid.as_str()),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .len();

        let _ = writeln_s(
            &mut o,
            format!(
                "netlist: {} components, {} pin assignments; {} pad nets changed",
                self.comp_count, self.pin_count, n_nets
            ),
        );
        if n_pins > 0 {
            let _ = writeln_s(&mut o, format!("  {n_pins} pad pin function/type value(s) changed"));
        }
        if !self.dup_refs.is_empty() {
            let _ = writeln_s(
                &mut o,
                format!(
                    "  WARNING: the netlist gives several components the same reference: {}. Only one footprint per reference is placed; fix the schematic.",
                    self.dup_refs.join(", ")
                ),
            );
        }
        if !added.is_empty() {
            let _ = writeln_s(
                &mut o,
                format!("  added {} footprint(s) beside the board, ready to place: {}", added.len(), list_items(&added)),
            );
        }
        if !cleared.is_empty() {
            let _ = writeln_s(
                &mut o,
                format!(
                    "  nets cleared from {} pad(s) the netlist no longer connects: {}",
                    cleared.len(),
                    list_items(&cleared)
                ),
            );
        }
        if fields_updated > 0 {
            let _ = writeln_s(
                &mut o,
                format!("  netlist fields updated on {fields_updated} footprint(s) ([fields] in ticad.toml chooses which)"),
            );
        }
        append_diagnostics(
            &mut o,
            &[],
            &self.not_found,
            self.not_added_count,
            &self.pins_without_pad,
            &self.unused_pads,
            &self.fp_mismatch,
            &self.extra,
        );
        let unrouted = engine.connectivity().map(|c| c.ratsnest.len()).unwrap_or(0);
        o.push_str(&format!("  unrouted now: {unrouted}"));
        o
    }
}

fn edit_fp<'a>(board: &Board, map: &'a mut BTreeMap<String, Footprint>, uuid: &str) -> Option<&'a mut Footprint> {
    if !map.contains_key(uuid) {
        let orig = board.footprints.iter().find(|f| f.uuid == uuid)?.clone();
        map.insert(uuid.to_owned(), orig);
    }
    map.get_mut(uuid)
}

fn list_items(v: &[String]) -> String {
    let mut s = v.iter().take(30).cloned().collect::<Vec<_>>().join(" ");
    if v.len() > 30 {
        s.push_str(&format!(" ... (+{})", v.len() - 30));
    }
    s
}

#[allow(clippy::too_many_arguments)]
fn append_diagnostics(
    o: &mut String,
    dup_refs: &[String],
    not_found: &[String],
    not_added_count: usize,
    pins_without_pad: &[String],
    unused_pads: &[String],
    fp_mismatch: &[String],
    extra: &[String],
) {
    if !dup_refs.is_empty() {
        let _ = writeln_s(
            o,
            format!(
                "  WARNING: the netlist gives several components the same reference: {}. Only one footprint per reference is placed; fix the schematic.",
                dup_refs.join(", ")
            ),
        );
    }
    if !not_found.is_empty() {
        let _ = writeln_s(o, format!("  NOT ADDED ({not_added_count} components):"));
        for x in not_found.iter().take(20) {
            let _ = writeln_s(o, format!("    {x}"));
        }
        o.push_str("    (pass --lib DIR for project footprint folders or .pretty libraries)\n");
    }
    if !pins_without_pad.is_empty() {
        let _ = writeln_s(
            o,
            format!(
                "  PIN/PAD MISMATCH: netlist pins with no pad on the footprint ({}): {}",
                pins_without_pad.len(),
                list_items(pins_without_pad)
            ),
        );
    }
    if !unused_pads.is_empty() {
        let _ = writeln_s(
            o,
            format!(
                "  pads the netlist does not use and the part does not mark no-connect ({}): {}",
                unused_pads.len(),
                list_items(unused_pads)
            ),
        );
    }
    if !fp_mismatch.is_empty() {
        let _ = writeln_s(
            o,
            format!("  footprint differs from the netlist ({}): {}", fp_mismatch.len(), fp_mismatch.join("; ")),
        );
    }
    if !extra.is_empty() {
        let _ = writeln_s(
            o,
            format!("  on the board but not in the netlist ({}): {}", extra.len(), list_items(extra)),
        );
    }
}

fn writeln_s(o: &mut String, s: String) -> std::fmt::Result {
    use std::fmt::Write;
    writeln!(o, "{s}")
}

/// Lay newly added footprints out in rows to the right of the board, by courtyard size.
fn arrange_positions(board: &Board, added: &mut [Footprint]) {
    let new: BTreeSet<&str> = added.iter().map(|f| f.reference.as_str()).collect();
    let others = board.footprints.iter().filter(|f| !new.contains(f.reference.as_str()));
    let mut area = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .fold(Rect::EMPTY, |r, g| r.union(&ticad_model::geom::graphic_bbox(g)));
    if area.is_empty() {
        area = others.fold(Rect::EMPTY, |r, f| r.union(&crate::courtyard(f)));
    }
    let (x0, y0, row_w) = if area.is_empty() {
        (0, 0, 80_000_000)
    } else {
        (area.max.x + 5_000_000, area.min.y, area.width().max(area.height()).max(60_000_000))
    };
    let mut items: Vec<(usize, Rect)> = added.iter().enumerate().map(|(i, f)| (i, crate::courtyard(f))).collect();
    items.sort_by_key(|(i, r)| (std::cmp::Reverse(r.height()), added[*i].reference.clone()));
    let gap = 1_000_000;
    let (mut x, mut y, mut row_h) = (x0, y0, 0);
    for (i, r) in items {
        let f = &mut added[i];
        let (w, h) = (r.width().max(1_000_000), r.height().max(1_000_000));
        if x > x0 && x + w > x0 + row_w {
            x = x0;
            y += row_h + gap;
            row_h = 0;
        }
        let off = Point::new(f.pos.x - r.min.x, f.pos.y - r.min.y);
        let p = if r.is_empty() { Point::new(x, y) } else { Point::new(x + off.x, y + off.y) };
        let mut tmp = Board::new();
        tmp.footprints.push(f.clone());
        let _ = ticad_core::ops::apply(
            &mut tmp,
            Op::PlaceFootprint { reference: f.reference.clone(), pos: p, angle: f.angle },
        );
        *f = tmp.footprints[0].clone();
        x += w + gap;
        row_h = row_h.max(h);
    }
}

fn parse_lib_footprint(board: &Board, m: &Sexpr, c: &NetComp, fields: &ticad_fab::outputs::Fields) -> Result<Footprint, String> {
    let node = footprint_node(m, c, (0.0, 0.0), fields)?;
    let mut scratch = Board::new();
    scratch.layers = board.layers.clone();
    scratch.stack = board.stack.clone();
    let legacy = HashMap::new();
    match ticad_model::read::item_from_node(&mut scratch, &node, &legacy) {
        Some(Item::Footprint(mut f)) => {
            // Every footprint placed from a library records where it came from (T3.087).
            if let Ok(id) = ticad_lib::LibId::parse(&c.footprint) {
                ticad_lib::stamp_identity(&mut f, &id, None);
            }
            Ok(f)
        }
        _ => Err("the library footprint did not read back".into()),
    }
}

fn lib_id_matches(board_lib_id: &str, netlist_fp: &str) -> bool {
    if netlist_fp.is_empty() || netlist_fp == board_lib_id {
        return true;
    }
    let short = netlist_fp.rsplit(':').next().unwrap_or("");
    board_lib_id.ends_with(&format!(":{short}"))
}

/// Plan a netlist update against an immutable board [`Snapshot`], returning an [`Eco`] without
/// modifying the board. Footprints are matched by persistent `symbol_path` first, falling back
/// to `reference`.
pub fn plan_update(snapshot: &Snapshot, nl: &Netlist, options: &PlanOptions) -> R<Eco> {
    let b = &snapshot.board;
    let mut seen_refs: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &nl.comps {
        *seen_refs.entry(c.reference.as_str()).or_default() += 1;
    }
    let dup_refs: Vec<String> = seen_refs
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(r, n)| format!("{r} ({n}x)"))
        .collect();

    // Match netlist components to board footprints: persistent symbol path first, then reference.
    let mut by_path: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_ref: BTreeMap<&str, usize> = BTreeMap::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        let sp = f.symbol_path();
        if !sp.is_empty() {
            by_path.entry(sp).or_insert(fi);
        }
        if !f.reference.is_empty() {
            by_ref.entry(f.reference.as_str()).or_insert(fi);
        }
    }

    let mut matched_fp: Vec<Option<usize>> = vec![None; nl.comps.len()];
    let mut used_fp: BTreeSet<usize> = BTreeSet::new();

    if options.match_by == MatchBy::PersistentId {
        for (ci, c) in nl.comps.iter().enumerate() {
            if !c.symbol_path.is_empty()
                && let Some(&fi) = by_path.get(c.symbol_path.as_str())
                && used_fp.insert(fi)
            {
                matched_fp[ci] = Some(fi);
            }
        }
    }
    for (ci, c) in nl.comps.iter().enumerate() {
        if matched_fp[ci].is_none()
            && let Some(&fi) = by_ref.get(c.reference.as_str())
            && used_fp.insert(fi)
        {
            matched_fp[ci] = Some(fi);
        }
    }

    let mut changes: Vec<Change> = Vec::new();
    let mut not_found: Vec<String> = Vec::new();
    let mut failed: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();

    let missing: Vec<&NetComp> = nl
        .comps
        .iter()
        .enumerate()
        .filter(|(ci, _)| matched_fp[*ci].is_none())
        .map(|(_, c)| c)
        .collect();

    let fl = FootprintLibs::new(&options.libs, options.board_path.as_deref());
    let mut lib_cache: BTreeMap<String, Result<Sexpr, String>> = BTreeMap::new();
    let mut load_lib = |lib_id: &str| -> Result<Sexpr, String> {
        lib_cache
            .entry(lib_id.to_owned())
            .or_insert_with(|| match fl.find(lib_id) {
                Ok(p) => std::fs::read_to_string(&p)
                    .map_err(|e| format!("{}: {e}", p.display()))
                    .and_then(|s| ticad_sexpr::parse(&s).map_err(|e| format!("{}: {e}", p.display()))),
                Err(tried) => Err(format!(
                    "not found (looked in {}){}",
                    tried.iter().take(4).map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
                    fl.undefined_note()
                )),
            })
            .clone()
    };

    let mut added_fps: Vec<Footprint> = Vec::new();
    for c in &missing {
        if c.footprint.is_empty() {
            not_found.push(format!("{} (the netlist gives no footprint)", c.reference));
            continue;
        }
        match load_lib(&c.footprint) {
            Ok(m) => match parse_lib_footprint(b, &m, c, &options.fields) {
                Ok(fp) => added_fps.push(fp),
                Err(e) => failed.entry(c.footprint.clone()).or_insert_with(|| (Vec::new(), e)).0.push(c.reference.clone()),
            },
            Err(e) => failed.entry(c.footprint.clone()).or_insert_with(|| (Vec::new(), e)).0.push(c.reference.clone()),
        }
    }
    for (fp, (refs, why)) in failed {
        not_found.push(format!("{fp} for {}: {why}", refs.join(" ")));
    }
    let not_added_count = missing.len().saturating_sub(added_fps.len());

    let mut added_uuids: BTreeSet<String> = BTreeSet::new();
    let mut added_by_ref: BTreeMap<String, String> = BTreeMap::new();
    if !added_fps.is_empty() {
        arrange_positions(b, &mut added_fps);
        for fp in added_fps {
            added_uuids.insert(fp.uuid.clone());
            added_by_ref.insert(fp.reference.clone(), fp.uuid.clone());
            changes.push(Change {
                id: ChangeId(format!("add:{}", fp.reference)),
                kind: ChangeKind::AddFootprint {
                    reference: fp.reference.clone(),
                    lib_id: fp.lib_id.clone(),
                    footprint: Box::new(fp),
                },
                included: true,
            });
        }
    }

    // Matched footprints: reference re-annotation, symbol path link, value, fields, replacement.
    let mut fp_mismatch: Vec<String> = Vec::new();
    for (ci, c) in nl.comps.iter().enumerate() {
        let Some(fi) = matched_fp[ci] else { continue };
        let f = &b.footprints[fi];
        let is_locked = ticad_core::lock::is_locked(b, &f.uuid);

        if f.reference != c.reference {
            changes.push(Change {
                id: ChangeId(format!("ref:{}", f.uuid)),
                kind: ChangeKind::ChangeReference {
                    uuid: f.uuid.clone(),
                    old_ref: f.reference.clone(),
                    new_ref: c.reference.clone(),
                },
                included: true,
            });
        }

        if f.symbol_path().is_empty() && !c.symbol_path.is_empty() {
            changes.push(Change {
                id: ChangeId(format!("path:{}", f.uuid)),
                kind: ChangeKind::LinkSymbolPath {
                    uuid: f.uuid.clone(),
                    reference: c.reference.clone(),
                    symbol_path: c.symbol_path.clone(),
                },
                included: true,
            });
        }

        if !lib_id_matches(&f.lib_id, &c.footprint) {
            if options.replace_footprints
                && (options.override_locks || !is_locked)
                && let Ok(m) = load_lib(&c.footprint)
                && let Ok(mut new_fp) = parse_lib_footprint(b, &m, c, &options.fields)
            {
                ticad_core::ops::place_footprint_in_place(&mut new_fp, f.pos, f.angle);
                new_fp.layer = f.layer;
                new_fp.locked = f.locked;
                // The part's link to an Altium schematic (UNIQUEID, SOURCE*) belongs to the
                // component, not to the footprint drawing: keep it on the replacement.
                for fld in f.fields.iter().filter(|fld| is_altium_link_field(&fld.name)) {
                    if new_fp.field(&fld.name).is_none() {
                        new_fp.fields.push(fld.clone());
                    }
                }
                changes.push(Change {
                    id: ChangeId(format!("replace:{}", f.uuid)),
                    kind: ChangeKind::ReplaceFootprint {
                        uuid: f.uuid.clone(),
                        reference: c.reference.clone(),
                        old_lib_id: f.lib_id.clone(),
                        new_lib_id: c.footprint.clone(),
                        footprint: Box::new(new_fp),
                    },
                    included: true,
                });
                continue;
            }
            fp_mismatch.push(format!("{} (netlist {}, board {})", c.reference, c.footprint, f.lib_id));
        }

        if f.value != c.value {
            changes.push(Change {
                id: ChangeId(format!("val:{}", f.uuid)),
                kind: ChangeKind::ChangeValue {
                    uuid: f.uuid.clone(),
                    reference: c.reference.clone(),
                    old_value: f.value.clone(),
                    new_value: c.value.clone(),
                },
                included: true,
            });
        }

        if options.update_fields {
            for (k, v) in &c.props {
                if options.fields.carries(k) && f.prop(k) != Some(v.as_str()) {
                    changes.push(Change {
                        id: ChangeId(format!("field:{}:{k}", f.uuid)),
                        kind: ChangeKind::ChangeField {
                            uuid: f.uuid.clone(),
                            reference: c.reference.clone(),
                            name: k.clone(),
                            old_value: f.prop(k).map(str::to_owned),
                            new_value: v.clone(),
                        },
                        included: true,
                    });
                }
            }
        }

        if options.remove_extra_fields {
            for uf in f.user_fields() {
                if options.fields.carries(&uf.name)
                    && !uf.name.starts_with("altium:")
                    && !c.props.iter().any(|(k, _)| k.eq_ignore_ascii_case(&uf.name))
                {
                    changes.push(Change {
                        id: ChangeId(format!("rm_field:{}:{}", f.uuid, uf.name)),
                        kind: ChangeKind::RemoveField {
                            uuid: f.uuid.clone(),
                            reference: c.reference.clone(),
                            name: uf.name.clone(),
                            old_value: uf.text.clone(),
                        },
                        included: true,
                    });
                }
            }
        }
    }

    // Transfer schematic groups and apply design block layouts when enabled.
    for (ci, c) in nl.comps.iter().enumerate() {
        let (fp_uuid, fp_key, existing_fp) = if let Some(fi) = matched_fp[ci] {
            let f = &b.footprints[fi];
            (f.uuid.clone(), f.uuid.clone(), Some(f))
        } else if let Some(uuid) = added_by_ref.get(&c.reference) {
            (uuid.clone(), c.reference.clone(), None)
        } else {
            continue;
        };

        if options.transfer_groups
            && let Some(group_name) = &c.group
        {
            let already_in_group = b
                .groups
                .iter()
                .any(|g| g.name == *group_name && g.members.contains(&fp_uuid));
            if !already_in_group {
                changes.push(Change {
                    id: ChangeId(format!("group:{fp_key}:{group_name}")),
                    kind: ChangeKind::TransferGroup {
                        footprint_uuid: fp_uuid.clone(),
                        reference: c.reference.clone(),
                        group_name: group_name.clone(),
                    },
                    included: true,
                });
            }
        }

        if options.apply_design_blocks
            && let Some(blk) = nl.design_blocks.get(&c.reference)
        {
            let is_locked = existing_fp.is_some_and(|f| ticad_core::lock::is_locked(b, &f.uuid));
            if options.override_locks || !is_locked {
                let differs = existing_fp.is_none_or(|f| {
                    f.pos != blk.pos
                        || (f.angle - blk.angle).abs() > 1e-6
                        || blk.layer.is_some_and(|l| l != f.layer)
                });
                if differs {
                    changes.push(Change {
                        id: ChangeId(format!("block:{fp_key}:{}", blk.block_name)),
                        kind: ChangeKind::ApplyDesignBlockLayout {
                            uuid: fp_uuid,
                            reference: c.reference.clone(),
                            block_name: blk.block_name.clone(),
                            pos: blk.pos,
                            angle: blk.angle,
                            layer: blk.layer,
                        },
                        included: true,
                    });
                }
            }
        }
    }

    // Extra footprints on the board not in the netlist.
    // Board-only footprints (REQ_BRD_201) are never proposed for removal.
    let mut extra: Vec<String> = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        if used_fp.contains(&fi) || f.is_board_only() || f.reference.starts_with('#') || f.reference.is_empty() {
            continue;
        }
        let is_locked = ticad_core::lock::is_locked(b, &f.uuid);
        if options.remove_extra && (options.override_locks || !is_locked) {
            changes.push(Change {
                id: ChangeId(format!("rm:{}", f.uuid)),
                kind: ChangeKind::RemoveFootprint {
                    uuid: f.uuid.clone(),
                    reference: f.reference.clone(),
                },
                included: true,
            });
        } else {
            extra.push(f.reference.clone());
        }
    }

    // Build a local planned board to compute pad pin-info and pad-net diffs.
    let mut planned: Board = (**b).clone();
    for c in &changes {
        match &c.kind {
            ChangeKind::AddFootprint { footprint, .. } => {
                planned.footprints.push((**footprint).clone());
            }
            ChangeKind::RemoveFootprint { uuid, .. } => {
                planned.footprints.retain(|f| f.uuid != *uuid);
            }
            ChangeKind::ReplaceFootprint { uuid, footprint, .. } => {
                if let Some(slot) = planned.footprints.iter_mut().find(|f| f.uuid == *uuid) {
                    *slot = (**footprint).clone();
                }
            }
            ChangeKind::ChangeReference { uuid, new_ref, .. } => {
                if let Some(fp) = planned.footprints.iter_mut().find(|f| f.uuid == *uuid) {
                    fp.reference = new_ref.clone();
                }
            }
            _ => {}
        }
    }

    let netlisted: BTreeMap<&str, &NetComp> = nl.comps.iter().map(|c| (c.reference.as_str(), c)).collect();
    let mut pins_without_pad: Vec<String> = Vec::new();

    let fp_key = |f: &Footprint| -> String {
        if added_uuids.contains(&f.uuid) { f.reference.clone() } else { f.uuid.clone() }
    };

    for ((r, p), (function, pin_type)) in &nl.pin_info {
        for (fi, pi) in planned.find_pads(&format!("{r}.{p}")) {
            let f = &planned.footprints[fi];
            let pad = &f.pads[pi];
            if pad.pin_function != *function || pad.pin_type != *pin_type {
                changes.push(Change {
                    id: ChangeId(format!("pin:{}:{pi}", fp_key(f))),
                    kind: ChangeKind::ChangePinInfo {
                        uuid: f.uuid.clone(),
                        reference: r.clone(),
                        pad_index: pi,
                        pad: p.clone(),
                        function: function.clone(),
                        pin_type: pin_type.clone(),
                    },
                    included: true,
                });
            }
        }
    }

    for ((r, p), net) in &nl.pins {
        match planned.find_pad(&format!("{r}.{p}")) {
            Some((fi, pi)) => {
                let f = &planned.footprints[fi];
                let old_net = planned.net_name(f.pads[pi].net).to_owned();
                if old_net != *net {
                    changes.push(Change {
                        id: ChangeId(format!("net:{}:{p}", fp_key(f))),
                        kind: ChangeKind::ChangeNet {
                            uuid: f.uuid.clone(),
                            reference: r.clone(),
                            pad: p.clone(),
                            old_net,
                            new_net: net.clone(),
                        },
                        included: true,
                    });
                }
            }
            None if netlisted.contains_key(r.as_str()) && planned.footprint(r).is_some() => {
                pins_without_pad.push(format!("{r}.{p}"));
            }
            None => {}
        }
    }

    // Jumper groups (REQ_LIB_024).
    let mut jumper_fill: BTreeMap<(String, String), String> = BTreeMap::new();
    for f in &planned.footprints {
        if !netlisted.contains_key(f.reference.as_str()) {
            continue;
        }
        for group in &f.jumper_groups {
            let Some(net) = group.iter().find_map(|num| nl.pins.get(&(f.reference.clone(), num.clone()))) else {
                continue;
            };
            for p in f
                .pads
                .iter()
                .filter(|p| group.contains(&p.number) && !nl.pins.contains_key(&(f.reference.clone(), p.number.clone())))
            {
                jumper_fill.insert((f.reference.clone(), p.number.clone()), net.clone());
            }
        }
    }
    for ((r, p), net) in &jumper_fill {
        for (fi, pi) in planned.find_pads(&format!("{r}.{p}")) {
            let f = &planned.footprints[fi];
            let old_net = planned.net_name(f.pads[pi].net).to_owned();
            if old_net != *net {
                changes.push(Change {
                    id: ChangeId(format!("net:{}:{p}", fp_key(f))),
                    kind: ChangeKind::ChangeNet {
                        uuid: f.uuid.clone(),
                        reference: r.clone(),
                        pad: p.clone(),
                        old_net,
                        new_net: net.clone(),
                    },
                    included: true,
                });
            }
        }
    }

    let mut unused_pads: Vec<String> = Vec::new();
    for f in &planned.footprints {
        let Some(c) = netlisted.get(f.reference.as_str()) else { continue };
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for p in &f.pads {
            if p.number.is_empty() || p.kind == PadKind::NpThruHole || !seen.insert(p.number.as_str()) {
                continue;
            }
            let nc = nl
                .no_connect
                .get(&(c.lib.clone(), c.part.clone()))
                .is_some_and(|s| s.contains(&p.number));
            if !nl.pins.contains_key(&(f.reference.clone(), p.number.clone()))
                && !nc
                && !p.number.starts_with("MP")
                && !jumper_fill.contains_key(&(f.reference.clone(), p.number.clone()))
            {
                unused_pads.push(format!("{}.{}", f.reference, p.number));
            }
        }
    }

    // Clear pin function/type on pads of netlisted footprints no longer in pin_info.
    for f in &planned.footprints {
        if !netlisted.contains_key(f.reference.as_str()) {
            continue;
        }
        for (pi, p) in f.pads.iter().enumerate() {
            if p.number.is_empty() || (p.pin_function.is_none() && p.pin_type.is_none()) {
                continue;
            }
            if !nl.pin_info.contains_key(&(f.reference.clone(), p.number.clone())) {
                changes.push(Change {
                    id: ChangeId(format!("pin:{}:{pi}", fp_key(f))),
                    kind: ChangeKind::ChangePinInfo {
                        uuid: f.uuid.clone(),
                        reference: f.reference.clone(),
                        pad_index: pi,
                        pad: p.number.clone(),
                        function: None,
                        pin_type: None,
                    },
                    included: true,
                });
            }
        }
    }

    // Clear nets on pads no longer connected by the netlist.
    for f in &planned.footprints {
        if !netlisted.contains_key(f.reference.as_str()) {
            continue;
        }
        let mut done: BTreeSet<&str> = BTreeSet::new();
        for p in &f.pads {
            if p.number.is_empty() || p.net.is_none() || !done.insert(p.number.as_str()) {
                continue;
            }
            if !nl.pins.contains_key(&(f.reference.clone(), p.number.clone()))
                && !jumper_fill.contains_key(&(f.reference.clone(), p.number.clone()))
            {
                changes.push(Change {
                    id: ChangeId(format!("net:{}:{}", fp_key(f), p.number)),
                    kind: ChangeKind::ChangeNet {
                        uuid: f.uuid.clone(),
                        reference: f.reference.clone(),
                        pad: p.number.clone(),
                        old_net: planned.net_name(p.net).to_owned(),
                        new_net: String::new(),
                    },
                    included: true,
                });
            }
        }
    }

    // Netclass assignments from the netlist. "Default" (or empty) means no assignment.
    for (net, cls) in &nl.net_classes {
        if cls == "Default" || cls.is_empty() {
            continue;
        }
        let classes = ticad_model::netclass::classes_of(&planned, net);
        let cs = planned.rules.netclasses();
        if classes.iter().any(|&ci| cs[ci].name == *cls) {
            continue;
        }
        let current = classes
            .first()
            .and_then(|&ci| cs.get(ci))
            .map(|c| c.name.as_str())
            .filter(|&name| name != "Default");
        changes.push(Change {
            id: ChangeId(format!("netclass:{net}")),
            kind: ChangeKind::ChangeNetClass {
                net: net.clone(),
                old_class: current.map(str::to_owned),
                new_class: cls.clone(),
            },
            included: true,
        });
    }

    changes.extend(crate::eco::rules::plan_rule_changes(&planned, nl));

    Ok(Eco {
        base_rev: snapshot.rev,
        changes,
        comp_count: nl.comps.len(),
        pin_count: nl.pins.len(),
        dup_refs,
        not_found,
        not_added_count,
        pins_without_pad,
        unused_pads,
        fp_mismatch,
        extra,
        source_text: nl.source_text.clone(),
        source_path: None,
        override_locks: options.override_locks,
        options: options.clone(),
    })
}

/// A footprint field holding the part's Altium schematic link (`altium:UNIQUEID`,
/// `altium:SOURCE*`), kept when the footprint is replaced from a library.
/// The fields that link a footprint imported from Altium to its schematic part: kept when the
/// footprint is replaced from a library. The other `altium:*` fields describe the old footprint
/// (its library, bodies, ...), so they go with it.
fn is_altium_link_field(name: &str) -> bool {
    name.strip_prefix("altium:").is_some_and(|k| {
        matches!(k, "UNIQUEID" | "SOURCEUNIQUEID" | "SOURCEHIERARCHICALPATH" | "SOURCEDESIGNATOR")
    })
}
