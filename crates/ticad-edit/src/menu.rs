//! Menus and toolbars as data over the registry. The default layout is derived from each
//! command's `menu` path and `toolbar` group; customisation is a list of operations replayed on
//! top of the derived default, so commands registered later still appear.

use crate::registry::Registry;
use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Command(String),
    Separator,
    Menu { name: String, children: Vec<Node> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Add { id: String, path: Vec<String>, index: usize },
    Remove { id: String },
    Move { id: String, path: Vec<String>, index: usize },
    AddSeparator { path: Vec<String>, index: usize },
    RemoveSeparator { path: Vec<String>, index: usize },
}

/// A customisable ordered tree: derived default plus recorded operations.
#[derive(Clone, Debug)]
pub struct Layout {
    kind: &'static str,
    ops: Vec<Op>,
    tree: Vec<Node>,
}

fn children<'a>(tree: &'a mut Vec<Node>, path: &[String]) -> &'a mut Vec<Node> {
    let Some((first, rest)) = path.split_first() else { return tree };
    let pos = match tree.iter().position(|n| matches!(n, Node::Menu { name, .. } if name == first)) {
        Some(p) => p,
        None => {
            tree.push(Node::Menu { name: first.clone(), children: vec![] });
            tree.len() - 1
        }
    };
    match &mut tree[pos] {
        Node::Menu { children: c, .. } => children(c, rest),
        _ => unreachable!(),
    }
}

/// Like `children` but never creates a menu.
fn find_children<'a>(tree: &'a mut Vec<Node>, path: &[String]) -> Option<&'a mut Vec<Node>> {
    let Some((first, rest)) = path.split_first() else { return Some(tree) };
    match tree.iter_mut().find(|n| matches!(n, Node::Menu { name, .. } if name == first)) {
        Some(Node::Menu { children: c, .. }) => find_children(c, rest),
        _ => None,
    }
}

fn check_text(what: &str, s: &str) -> Result<(), String> {
    if s.contains(['\t', '\n', '\r']) {
        return Err(format!("{what} {s:?} contains a tab or line break"));
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("empty command ID".into());
    }
    check_text("command ID", id)
}

fn parse_path(p: &str) -> Result<Vec<String>, String> {
    check_text("menu path", p)?;
    Ok(split_path(p))
}

fn remove_id(tree: &mut Vec<Node>, id: &str) -> bool {
    let mut found = false;
    tree.retain(|n| {
        let hit = matches!(n, Node::Command(c) if c == id);
        found |= hit;
        !hit
    });
    for n in tree.iter_mut() {
        if let Node::Menu { children, .. } = n {
            found |= remove_id(children, id);
        }
    }
    found
}

fn collect(tree: &[Node], out: &mut Vec<String>) {
    for n in tree {
        match n {
            Node::Command(c) => out.push(c.clone()),
            Node::Menu { children, .. } => collect(children, out),
            Node::Separator => {}
        }
    }
}

fn split_path(p: &str) -> Vec<String> {
    p.split('/').filter(|s| !s.is_empty()).map(String::from).collect()
}

impl Layout {
    fn apply(&mut self, op: &Op) {
        match op {
            // A move of a command absent from the tree (for example a default placement whose
            // command has left the registry) inserts it at the target, so it stays and is reported.
            Op::Add { id, path, index } | Op::Move { id, path, index } => {
                remove_id(&mut self.tree, id);
                let c = children(&mut self.tree, path);
                c.insert((*index).min(c.len()), Node::Command(id.clone()));
            }
            Op::Remove { id } => {
                remove_id(&mut self.tree, id);
            }
            Op::AddSeparator { path, index } => {
                let c = children(&mut self.tree, path);
                c.insert((*index).min(c.len()), Node::Separator);
            }
            Op::RemoveSeparator { path, index } => {
                if let Some(c) = find_children(&mut self.tree, path)
                    && matches!(c.get(*index), Some(Node::Separator)) {
                        c.remove(*index);
                    }
            }
        }
    }

    fn rebuild(&mut self, default: Vec<Node>) {
        self.tree = default;
        for op in self.ops.clone() {
            self.apply(&op);
        }
    }

    fn record(&mut self, op: Op) {
        self.apply(&op);
        self.ops.push(op);
    }

    /// The ordered tree.
    pub fn tree(&self) -> &[Node] {
        &self.tree
    }

    /// Command IDs in display order (depth first).
    pub fn commands(&self) -> Vec<String> {
        let mut v = vec![];
        collect(&self.tree, &mut v);
        v
    }

    /// Add a command (moving it if already present) at `path` (`Edit/Align`, empty for the
    /// top level) and `index`. Any ID is accepted, including ones registered later; an ID or
    /// path containing a tab or line break (or an empty ID) is rejected.
    pub fn add(&mut self, id: &str, path: &str, index: usize) -> Result<(), String> {
        check_id(id)?;
        self.record(Op::Add { id: id.into(), path: parse_path(path)?, index });
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        check_id(id)?;
        self.record(Op::Remove { id: id.into() });
        Ok(())
    }

    /// Move a command to `path` and `index`. An ID not in the tree is inserted there, so a
    /// customised command that later leaves the registry is kept and reported by `missing`.
    pub fn move_to(&mut self, id: &str, path: &str, index: usize) -> Result<(), String> {
        check_id(id)?;
        self.record(Op::Move { id: id.into(), path: parse_path(path)?, index });
        Ok(())
    }

    pub fn add_separator(&mut self, path: &str, index: usize) -> Result<(), String> {
        self.record(Op::AddSeparator { path: parse_path(path)?, index });
        Ok(())
    }

    /// Remove the separator at `index` of the menu at `path`; a no-op if there is none (an
    /// unknown menu is not created).
    pub fn remove_separator(&mut self, path: &str, index: usize) -> Result<(), String> {
        self.record(Op::RemoveSeparator { path: parse_path(path)?, index });
        Ok(())
    }

    /// Whether customisations exist.
    pub fn is_customised(&self) -> bool {
        !self.ops.is_empty()
    }

    /// Entries whose command is not in the registry (kept, but reported).
    pub fn missing(&self, registry: &Registry) -> Vec<String> {
        let mut v = self.commands();
        v.retain(|id| registry.get(id).is_none());
        v.sort();
        v.dedup();
        v
    }

    /// Deterministic text form of the customisation (the difference from the default).
    pub fn to_text(&self) -> String {
        let mut s = format!("ticad-{} 1\n", self.kind);
        for op in &self.ops {
            let line = match op {
                Op::Add { id, path, index } => format!("add\t{id}\t{}\t{index}", path.join("/")),
                Op::Remove { id } => format!("remove\t{id}"),
                Op::Move { id, path, index } => format!("move\t{id}\t{}\t{index}", path.join("/")),
                Op::AddSeparator { path, index } => format!("add-separator\t{}\t{index}", path.join("/")),
                Op::RemoveSeparator { path, index } => format!("remove-separator\t{}\t{index}", path.join("/")),
            };
            s.push_str(&line);
            s.push('\n');
        }
        s
    }

    fn load(&mut self, text: &str) -> Result<(), String> {
        let mut lines = text.lines();
        let want = format!("ticad-{} 1", self.kind);
        if lines.next() != Some(want.as_str()) {
            return Err(format!("expected header '{want}'"));
        }
        let mut ops = vec![];
        for (n, line) in lines.enumerate() {
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            let bad = || format!("line {}: malformed '{line}'", n + 2);
            let idx = |s: &str| s.parse::<usize>().map_err(|_| bad());
            ops.push(match f.as_slice() {
                ["add", id, p, i] => Op::Add { id: (*id).into(), path: split_path(p), index: idx(i)? },
                ["remove", id] => Op::Remove { id: (*id).into() },
                ["move", id, p, i] => Op::Move { id: (*id).into(), path: split_path(p), index: idx(i)? },
                ["add-separator", p, i] => Op::AddSeparator { path: split_path(p), index: idx(i)? },
                ["remove-separator", p, i] => Op::RemoveSeparator { path: split_path(p), index: idx(i)? },
                _ => return Err(bad()),
            });
        }
        self.ops = ops;
        Ok(())
    }
}

macro_rules! model {
    ($name:ident, $kind:expr, $derive:ident, $derive_iter:ident) => {
        #[derive(Clone, Debug)]
        pub struct $name(Layout);

        impl Deref for $name {
            type Target = Layout;
            fn deref(&self) -> &Layout {
                &self.0
            }
        }
        impl DerefMut for $name {
            fn deref_mut(&mut self) -> &mut Layout {
                &mut self.0
            }
        }
        impl $name {
            /// The default layout derived from the registry.
            pub fn new(registry: &Registry) -> $name {
                $name(Layout { kind: $kind, ops: vec![], tree: $derive(registry) })
            }

            /// Rebuild from the registry (after commands were added or removed), keeping the
            /// customisation.
            pub fn refresh(&mut self, registry: &Registry) {
                self.0.rebuild($derive(registry));
            }

            /// Drop all customisation and return to the derived default.
            pub fn reset(&mut self, registry: &Registry) {
                self.0.ops.clear();
                self.refresh(registry);
            }

            /// Restore from the text form over the current registry.
            pub fn from_text(registry: &Registry, text: &str) -> Result<$name, String> {
                let mut m = $name::new(registry);
                m.0.load(text)?;
                m.refresh(registry);
                Ok(m)
            }

            /// Build from a slice of command specs (for handlers holding `CommandCatalogHandle`).
            pub fn from_specs(specs: &[crate::registry::CommandSpec]) -> $name {
                $name(Layout {
                    kind: $kind,
                    ops: vec![],
                    tree: $derive_iter(specs.iter()),
                })
            }

            /// Restore from the text form over a slice of command specs.
            pub fn from_text_with_specs(
                specs: &[crate::registry::CommandSpec],
                text: &str,
            ) -> Result<$name, String> {
                let mut m = $name::from_specs(specs);
                m.0.load(text)?;
                m.0.rebuild($derive_iter(specs.iter()));
                Ok(m)
            }
        }
    };
}

fn default_menu<'a>(specs_iter: impl Iterator<Item = &'a crate::registry::CommandSpec>) -> Vec<Node> {
    let mut specs: Vec<_> = specs_iter.filter_map(|s| s.menu.as_ref().map(|m| (split_path(m), s))).collect();
    specs.sort_by(|a, b| (&a.0, &a.1.title, &a.1.id).cmp(&(&b.0, &b.1.title, &b.1.id)));
    let mut tree = vec![];
    for (path, s) in specs {
        children(&mut tree, &path).push(Node::Command(s.id.clone()));
    }
    tree
}

fn default_toolbar<'a>(specs_iter: impl Iterator<Item = &'a crate::registry::CommandSpec>) -> Vec<Node> {
    let mut specs: Vec<_> = specs_iter.filter_map(|s| s.toolbar.as_ref().map(|g| (g, s))).collect();
    specs.sort_by(|a, b| (a.0, &a.1.title, &a.1.id).cmp(&(b.0, &b.1.title, &b.1.id)));
    let mut tree = vec![];
    let mut seen = BTreeSet::new();
    for (group, s) in specs {
        if !seen.is_empty() && !seen.contains(group) {
            tree.push(Node::Separator);
        }
        seen.insert(group.clone());
        tree.push(Node::Command(s.id.clone()));
    }
    tree
}

fn default_menu_reg(registry: &Registry) -> Vec<Node> {
    default_menu(registry.iter())
}

fn default_toolbar_reg(registry: &Registry) -> Vec<Node> {
    default_toolbar(registry.iter())
}

model!(MenuModel, "menu", default_menu_reg, default_menu);
model!(ToolbarModel, "toolbar", default_toolbar_reg, default_toolbar);
