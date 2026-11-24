//! Menus and toolbars as data over the registry. The default layout is derived from the
//! command specs; customisation is stored as a list of operations applied on top of it, so
//! commands registered later (for example by plugins) still appear.

use crate::registry::Registry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Command(String),
    Separator,
    Submenu { name: String, items: Vec<Item> },
}

/// A command or a separator, the things `add` and `remove` work on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Command(String),
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Menu,
    Toolbar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Add { path: String, index: usize, entry: Entry },
    Remove { path: String, entry: Entry },
    Move { id: String, path: String, index: usize },
}

/// A customisable ordered tree of command IDs and separators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    kind: Kind,
    ops: Vec<Op>,
}

pub type MenuModel = Model;
pub type ToolbarModel = Model;

fn group(id: &str) -> &str {
    id.split('.').next().unwrap_or(id)
}

fn submenu<'a>(items: &'a mut Vec<Item>, path: &str, create: bool) -> Option<&'a mut Vec<Item>> {
    let mut cur = items;
    for part in path.split('/').filter(|p| !p.is_empty()) {
        let pos = cur.iter().position(|i| matches!(i, Item::Submenu { name, .. } if name == part));
        let pos = match pos {
            Some(p) => p,
            None if create => {
                cur.push(Item::Submenu { name: part.into(), items: vec![] });
                cur.len() - 1
            }
            None => return None,
        };
        let Item::Submenu { items, .. } = &mut cur[pos] else { unreachable!() };
        cur = items;
    }
    Some(cur)
}

fn remove_id(items: &mut Vec<Item>, id: &str) -> bool {
    if let Some(p) = items.iter().position(|i| matches!(i, Item::Command(c) if c == id)) {
        items.remove(p);
        return true;
    }
    items.iter_mut().any(|i| if let Item::Submenu { items, .. } = i { remove_id(items, id) } else { false })
}

fn to_item(e: &Entry) -> Item {
    match e {
        Entry::Command(c) => Item::Command(c.clone()),
        Entry::Separator => Item::Separator,
    }
}

impl Model {
    pub fn menu() -> MenuModel {
        Model { kind: Kind::Menu, ops: vec![] }
    }

    pub fn toolbar() -> ToolbarModel {
        Model { kind: Kind::Toolbar, ops: vec![] }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The toolbar is a single flat list, so it ignores the menu path.
    fn norm(&self, path: &str) -> String {
        if self.kind == Kind::Toolbar { String::new() } else { path.trim_matches('/').to_string() }
    }

    pub fn add(&mut self, path: &str, index: usize, entry: Entry) {
        let path = self.norm(path);
        self.ops.push(Op::Add { path, index, entry });
    }

    /// Remove the first matching entry in `path`; a default entry stays removed.
    pub fn remove(&mut self, path: &str, entry: Entry) {
        let path = self.norm(path);
        self.ops.push(Op::Remove { path, entry });
    }

    /// Move a command (from wherever it is) to `index` in `path`.
    pub fn move_to(&mut self, id: &str, path: &str, index: usize) {
        let path = self.norm(path);
        self.ops.push(Op::Move { id: id.into(), path, index });
    }

    /// Drop all customisation.
    pub fn reset(&mut self) {
        self.ops.clear();
    }

    pub fn is_customised(&self) -> bool {
        !self.ops.is_empty()
    }

    /// The layout derived from the registry alone.
    pub fn default_tree(&self, reg: &Registry) -> Vec<Item> {
        let mut root = Vec::new();
        let mut specs: Vec<_> = reg
            .iter()
            .filter_map(|s| match self.kind {
                Kind::Menu => s.menu.as_deref().map(|m| (m.trim_matches('/').to_string(), s)),
                Kind::Toolbar => s.icon.as_ref().map(|_| (String::new(), s)),
            })
            .collect();
        specs.sort_by(|a, b| (&a.0, &a.1.id).cmp(&(&b.0, &b.1.id)));
        for (path, s) in specs {
            let list = submenu(&mut root, &path, true).unwrap();
            if matches!(list.last(), Some(Item::Command(p)) if group(p) != group(&s.id)) {
                list.push(Item::Separator);
            }
            list.push(Item::Command(s.id.clone()));
        }
        root
    }

    /// The effective layout: the default with the customisation applied.
    pub fn tree(&self, reg: &Registry) -> Vec<Item> {
        let mut root = self.default_tree(reg);
        for op in &self.ops {
            match op {
                Op::Add { path, index, entry } => {
                    let list = submenu(&mut root, path, true).unwrap();
                    list.insert((*index).min(list.len()), to_item(entry));
                }
                Op::Remove { path, entry } => {
                    if let Some(list) = submenu(&mut root, path, false) {
                        let it = to_item(entry);
                        if let Some(p) = list.iter().position(|i| *i == it) {
                            list.remove(p);
                        }
                    }
                }
                Op::Move { id, path, index } => {
                    if remove_id(&mut root, id) {
                        let list = submenu(&mut root, path, true).unwrap();
                        list.insert((*index).min(list.len()), Item::Command(id.clone()));
                    }
                }
            }
        }
        root
    }

    /// Command IDs in the layout that are not (or no longer) in the registry. They stay in
    /// the layout so the user's choice survives a plugin being absent.
    pub fn missing(&self, reg: &Registry) -> Vec<String> {
        fn walk(items: &[Item], reg: &Registry, out: &mut Vec<String>) {
            for i in items {
                match i {
                    Item::Command(c) if reg.get(c).is_none() => out.push(c.clone()),
                    Item::Submenu { items, .. } => walk(items, reg, out),
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        walk(&self.tree(reg), reg, &mut out);
        out
    }

    /// Deterministic text form: a `kind` line, then one tab-separated line per operation.
    pub fn to_text(&self) -> String {
        let ent = |e: &Entry| match e {
            Entry::Command(c) => format!("cmd\t{c}"),
            Entry::Separator => "sep\t".to_string(),
        };
        let mut s = format!("kind\t{}\n", if self.kind == Kind::Menu { "menu" } else { "toolbar" });
        for op in &self.ops {
            match op {
                Op::Add { path, index, entry } => s += &format!("add\t{path}\t{index}\t{}\n", ent(entry)),
                Op::Remove { path, entry } => s += &format!("remove\t{path}\t{}\n", ent(entry)),
                Op::Move { id, path, index } => s += &format!("move\t{path}\t{index}\t{id}\n"),
            }
        }
        s
    }

    pub fn from_text(text: &str) -> Result<Model, String> {
        let mut lines = text.lines();
        let kind = match lines.next().map(|l| l.split('\t').collect::<Vec<_>>()).as_deref() {
            Some(["kind", "menu"]) => Kind::Menu,
            Some(["kind", "toolbar"]) => Kind::Toolbar,
            _ => return Err("missing or unknown 'kind' line".into()),
        };
        let entry = |k: &str, v: &str| match k {
            "cmd" => Ok(Entry::Command(v.to_string())),
            "sep" => Ok(Entry::Separator),
            _ => Err(format!("unknown entry kind '{k}'")),
        };
        let num = |s: &str| s.parse::<usize>().map_err(|_| format!("bad index '{s}'"));
        let mut ops = vec![];
        for (n, line) in lines.enumerate() {
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            let op = match f.as_slice() {
                ["add", p, i, k, v] => Op::Add { path: p.to_string(), index: num(i)?, entry: entry(k, v)? },
                ["remove", p, k, v] => Op::Remove { path: p.to_string(), entry: entry(k, v)? },
                ["move", p, i, id] => Op::Move { id: id.to_string(), path: p.to_string(), index: num(i)? },
                _ => return Err(format!("line {}: cannot parse '{line}'", n + 2)),
            };
            ops.push(op);
        }
        Ok(Model { kind, ops })
    }
}
