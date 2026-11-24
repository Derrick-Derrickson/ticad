//! Context commands and tooltips: which commands apply to the item under the cursor, the
//! selection and the active tool, and the tooltip content for one command. The GUI only renders
//! these models; nothing here names a particular command.

use crate::registry::{CommandSpec, Registry};
use ticad_engine::Engine;

/// What a command requires of the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionReq {
    #[default]
    Any,
    Empty,
    NonEmpty,
}

/// Plain-data context predicate of a command.
#[derive(Clone, Debug, Default)]
pub struct ContextSpec {
    /// Item kinds (for example `track`, `footprint`) the command applies to. When non-empty, the
    /// item under the cursor or a selected item must be of one of these kinds.
    pub item_kinds: Vec<String>,
    pub selection: SelectionReq,
    /// Active tools in which the command applies; empty means any tool.
    pub tools: Vec<String>,
}

impl ContextSpec {
    fn applies(&self, under_cursor: Option<&str>, selection: &[&str], tool: Option<&str>) -> bool {
        let sel_ok = match self.selection {
            SelectionReq::Any => true,
            SelectionReq::Empty => selection.is_empty(),
            SelectionReq::NonEmpty => !selection.is_empty(),
        };
        let kind_ok = self.item_kinds.is_empty()
            || under_cursor.into_iter().chain(selection.iter().copied()).any(|k| self.item_kinds.iter().any(|w| w == k));
        let tool_ok = self.tools.is_empty() || tool.is_some_and(|t| self.tools.iter().any(|w| w == t));
        sel_ok && kind_ok && tool_ok
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: String,
    pub title: String,
    pub binding: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuModel {
    pub items: Vec<MenuItem>,
}

/// The commands that apply, in a fixed order (by command ID).
pub fn context_menu(registry: &Registry, under_cursor: Option<&str>, selection: &[&str], tool: Option<&str>) -> MenuModel {
    let items = registry
        .iter()
        .filter(|s| s.context.as_ref().is_some_and(|c| c.applies(under_cursor, selection, tool)))
        .map(|s: &CommandSpec| MenuItem { id: s.id.clone(), title: s.title.clone(), binding: s.bindings.first().cloned() })
        .collect();
    MenuModel { items }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    pub title: String,
    pub description: String,
    pub binding: Option<String>,
    pub disabled_reason: Option<String>,
}

/// Tooltip content for a command by ID or alias. The disabled reason is filled when an engine
/// is given and the command cannot run now.
pub fn tooltip(registry: &Registry, engine: Option<&Engine>, id: &str) -> Option<Tooltip> {
    let s = registry.get(id)?;
    let disabled_reason = engine.and_then(|e| registry.enabled(&s.id, e).err());
    Some(Tooltip { title: s.title.clone(), description: s.description.clone(), binding: s.bindings.first().cloned(), disabled_reason })
}
