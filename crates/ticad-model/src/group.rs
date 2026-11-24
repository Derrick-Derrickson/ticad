//! Item groups (KiCad's `(group ...)` node) and the generated-object container.
//!
//! A group names a set of members by UUID. A member is a component, track, via, graphic, zone or
//! another group. An item is in at most one group, and groups form a forest (no cycles). The
//! groups are stored in `Board::groups` and read from and written to the `(group ...)` nodes of
//! the board file.
//!
//! A `Generated` object owns plain members produced from parameters (tuning patterns,
//! teardrops, stitching vias). Here it is data only: regeneration belongs to later tasks.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::board::Board;
use crate::item::ItemId;
use ticad_sexpr::Sexpr;

/// A named group of items and nested groups, members given by UUID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub uuid: String,
    pub members: Vec<String>,
}

/// Why a group change was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupError {
    /// No group has this index.
    Unknown(usize),
    /// The member is already in another group.
    AlreadyGrouped { member: String },
    /// The member is listed twice in one group.
    Duplicate { member: String },
    /// The group would contain itself, directly or through other groups.
    Cycle { group: String },
}

impl fmt::Display for GroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GroupError::Unknown(i) => write!(f, "no group {i}"),
            GroupError::AlreadyGrouped { member } => write!(f, "{member} is already in a group"),
            GroupError::Duplicate { member } => write!(f, "{member} is listed twice in one group"),
            GroupError::Cycle { group } => write!(f, "group {group} would contain itself"),
        }
    }
}

impl std::error::Error for GroupError {}

/// KiCad 8 writes a group's id as `(uuid ..)` from this file version on; earlier files use `(id ..)`.
const GROUP_UUID_TOKEN_SINCE: u32 = 20231231;

impl Group {
    /// Read a KiCad `(group "name" (uuid "uuid") (members "uuid" ...))` node (or the older `(id ..)`).
    pub fn from_node(e: &Sexpr) -> Group {
        Group {
            name: e.arg(0).and_then(Sexpr::as_str).unwrap_or("").to_owned(),
            uuid: e.child_str("uuid").or_else(|| e.child_str("id")).unwrap_or("").to_owned(),
            members: e
                .child("members")
                .map(|m| m.args().iter().filter_map(|a| a.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        }
    }

    /// The KiCad `(group ...)` node for this group, in the current format (`uuid`).
    pub fn to_node(&self) -> Sexpr {
        self.to_node_for(u32::MAX)
    }

    /// The `(group ...)` node for a board file of version `file_version`: `uuid` from
    /// [`GROUP_UUID_TOKEN_SINCE`] on, `id` before it. Version 0 (a board not read from a file) gets
    /// the current format.
    pub fn to_node_for(&self, file_version: u32) -> Sexpr {
        let a = Sexpr::atom;
        let token = if file_version != 0 && file_version < GROUP_UUID_TOKEN_SINCE { "id" } else { "uuid" };
        let mut members = vec![a("members")];
        members.extend(self.members.iter().map(Sexpr::string));
        Sexpr::List(vec![
            a("group"),
            Sexpr::string(&self.name),
            Sexpr::List(vec![a(token), Sexpr::string(&self.uuid)]),
            Sexpr::List(members),
        ])
    }
}

/// Generated object: an owner of plain members made from parameters, read and written in KiCad's
/// own top-level `(generated ...)` layout, as used for tuning patterns:
/// `(generated (uuid ..) (type tuning_pattern) (name ..) <parameter nodes> (members ..))`.
/// Parameters are kept as KiCad wrote them, in order, so a node reads back and writes out unchanged.
/// Here it is data only: regeneration belongs to later tasks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    pub uuid: String,
    /// KiCad's `(type ..)`, such as `tuning_pattern`.
    pub kind: String,
    /// KiCad's `(name ..)`.
    pub name: String,
    /// Every other child node (layer, base_line, target_length, ...), in file order.
    pub params: Vec<Sexpr>,
    pub members: Vec<String>,
}

/// Child heads of a `(generated ...)` node that are not parameters.
const GENERATED_FIXED: [&str; 4] = ["uuid", "type", "name", "members"];

impl Generated {
    pub fn to_node(&self) -> Sexpr {
        let a = Sexpr::atom;
        let mut v = vec![a("generated")];
        if !self.uuid.is_empty() {
            v.push(Sexpr::List(vec![a("uuid"), Sexpr::string(&self.uuid)]));
        }
        if !self.kind.is_empty() {
            v.push(Sexpr::List(vec![a("type"), a(&self.kind)]));
        }
        if !self.name.is_empty() {
            v.push(Sexpr::List(vec![a("name"), Sexpr::string(&self.name)]));
        }
        v.extend(self.params.iter().cloned());
        let mut members = vec![a("members")];
        members.extend(self.members.iter().map(Sexpr::string));
        v.push(Sexpr::List(members));
        Sexpr::List(v)
    }

    pub fn from_node(e: &Sexpr) -> Option<Generated> {
        if !e.is("generated") {
            return None;
        }
        Some(Generated {
            uuid: e.child_str("uuid").unwrap_or("").to_owned(),
            kind: e.child_str("type").unwrap_or("").to_owned(),
            name: e.child_str("name").unwrap_or("").to_owned(),
            params: e.args().iter().filter(|c| c.head().is_some_and(|h| !GENERATED_FIXED.contains(&h))).cloned().collect(),
            members: e
                .child("members")
                .map(|m| m.args().iter().filter_map(|a| a.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        })
    }
}

/// A group as the checks see it: borrowed, so validating a change copies nothing.
struct View<'a> {
    uuid: &'a str,
    members: &'a [String],
}

fn view(g: &Group) -> View<'_> {
    View { uuid: &g.uuid, members: &g.members }
}

/// Checks the whole group list: no member listed twice or in two groups, and no cycle.
fn validate(groups: &[View<'_>]) -> Result<(), GroupError> {
    let mut owner: HashSet<&str> = HashSet::new();
    for g in groups {
        let mut here: HashSet<&str> = HashSet::new();
        for m in g.members {
            if !here.insert(m.as_str()) {
                return Err(GroupError::Duplicate { member: m.clone() });
            }
            if !owner.insert(m.as_str()) {
                return Err(GroupError::AlreadyGrouped { member: m.clone() });
            }
        }
    }
    // Depth-first search over "group i contains group j" edges.
    let by_uuid: HashMap<&str, usize> = groups.iter().enumerate().map(|(i, g)| (g.uuid, i)).collect();
    // 0 = unvisited, 1 = on the current path, 2 = done.
    let mut state = vec![0u8; groups.len()];
    fn visit(i: usize, groups: &[View<'_>], by_uuid: &HashMap<&str, usize>, state: &mut [u8]) -> Result<(), GroupError> {
        match state[i] {
            1 => return Err(GroupError::Cycle { group: groups[i].uuid.to_owned() }),
            2 => return Ok(()),
            _ => {}
        }
        state[i] = 1;
        for m in groups[i].members {
            if let Some(&j) = by_uuid.get(m.as_str()) {
                visit(j, groups, by_uuid, state)?;
            }
        }
        state[i] = 2;
        Ok(())
    }
    for i in 0..groups.len() {
        visit(i, groups, &by_uuid, &mut state)?;
    }
    Ok(())
}

impl Board {
    /// Index of the group with this UUID.
    pub fn group_index_of_uuid(&self, uuid: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.uuid == uuid)
    }

    /// Index of the group that directly holds the item (or group) with this UUID.
    pub fn group_of_uuid(&self, uuid: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.members.iter().any(|m| m == uuid))
    }

    /// Index of the group that directly holds `item`, if any.
    pub fn group_of(&self, item: ItemId) -> Option<usize> {
        let uuid = self.item(item)?.uuid().to_owned();
        self.group_of_uuid(&uuid)
    }

    /// Index of the outermost group that holds `item`: the group holding it, then the group
    /// holding that group, and so on.
    pub fn outermost_group(&self, item: ItemId) -> Option<usize> {
        let mut cur = self.group_of(item)?;
        for _ in 0..self.groups.len() {
            match self.group_of_uuid(&self.groups[cur].uuid) {
                Some(parent) if parent != cur => cur = parent,
                _ => break,
            }
        }
        Some(cur)
    }

    /// UUIDs of every item in the group, at any depth, in member order. Nested groups are
    /// expanded and not listed themselves. An unknown group index gives an empty list.
    pub fn members_deep(&self, group: usize) -> Vec<String> {
        fn walk(b: &Board, i: usize, out: &mut Vec<String>, seen: &mut HashSet<usize>) {
            if !seen.insert(i) {
                return;
            }
            for m in &b.groups[i].members {
                match b.group_index_of_uuid(m) {
                    Some(j) => walk(b, j, out, seen),
                    None => out.push(m.clone()),
                }
            }
        }
        let mut out = Vec::new();
        if group < self.groups.len() {
            walk(self, group, &mut out, &mut HashSet::new());
        }
        out
    }

    /// Adds a group. An empty UUID gets a fresh one. Refused, and the board unchanged, if a
    /// member is already grouped, listed twice, or the nesting would form a cycle.
    pub fn add_group(&mut self, mut group: Group) -> Result<usize, GroupError> {
        if group.uuid.is_empty() {
            group.uuid = uuid::Uuid::new_v4().to_string();
        }
        {
            let mut views: Vec<View<'_>> = self.groups.iter().map(view).collect();
            views.push(view(&group));
            validate(&views)?;
        }
        self.groups.push(group);
        Ok(self.groups.len() - 1)
    }

    /// Replaces the members of group `index`, with the same checks as [`Board::add_group`].
    pub fn set_group_members(&mut self, index: usize, members: Vec<String>) -> Result<(), GroupError> {
        let id = self.groups.id_at(index).ok_or(GroupError::Unknown(index))?;
        {
            let mut views: Vec<View<'_>> = self.groups.iter().map(view).collect();
            views[index].members = &members;
            validate(&views)?;
        }
        self.groups.get_mut(id).expect("indexed group is live").members = members;
        Ok(())
    }

    /// Checks the groups as they are (for a board read from a file).
    pub fn check_groups(&self) -> Result<(), GroupError> {
        let views: Vec<View<'_>> = self.groups.iter().map(view).collect();
        validate(&views)
    }
}
