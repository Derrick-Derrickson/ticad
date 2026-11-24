//! Context menus and tooltips built from command specs. No command is named here: the menu is
//! whatever the registry's specs declare through their `context` predicate.

use crate::registry::Registry;
use ticad_engine::Engine;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionState {
    #[default]
    Any,
    Empty,
    NonEmpty,
}

/// Plain-data predicate. Every non-empty condition must hold.
#[derive(Clone, Debug, Default)]
pub struct ContextSpec {
    /// Kinds (for example `track`) the item under the cursor must be one of. Empty means no
    /// condition on the cursor.
    pub cursor_kinds: Vec<String>,
    /// Kinds of which at least one selected item must be. Empty means no condition on the
    /// selection's kinds. Independent of `cursor_kinds`; both must hold when both are set.
    pub selection_kinds: Vec<String>,
    pub selection: SelectionState,
    /// Active tools in which the command applies. Empty means any tool.
    pub tools: Vec<String>,
}

impl ContextSpec {
    pub fn matches(&self, under_cursor: Option<&str>, selection: &[&str], tool: Option<&str>) -> bool {
        let cursor_ok = self.cursor_kinds.is_empty() || under_cursor.is_some_and(|k| self.cursor_kinds.iter().any(|w| w == k));
        let kinds_ok = self.selection_kinds.is_empty() || selection.iter().any(|k| self.selection_kinds.iter().any(|w| w == k));
        let sel_ok = match self.selection {
            SelectionState::Any => true,
            SelectionState::Empty => selection.is_empty(),
            SelectionState::NonEmpty => !selection.is_empty(),
        };
        let tool_ok = self.tools.is_empty() || tool.is_some_and(|t| self.tools.iter().any(|w| w == t));
        cursor_ok && kinds_ok && sel_ok && tool_ok
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenuItem {
    pub id: String,
    pub title: String,
    pub binding: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextMenu {
    pub items: Vec<ContextMenuItem>,
}

/// The commands that apply, in registry order (sorted by ID), which is fixed.
pub fn context_menu(registry: &Registry, under_cursor: Option<&str>, selection: &[&str], tool: Option<&str>) -> ContextMenu {
    let items = registry
        .iter()
        .filter(|s| s.context.as_ref().is_some_and(|c| c.matches(under_cursor, selection, tool)))
        .map(|s| ContextMenuItem { id: s.id.clone(), title: s.title.clone(), binding: s.bindings.first().cloned() })
        .collect();
    ContextMenu { items }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    pub title: String,
    pub description: String,
    pub binding: Option<String>,
    pub disabled_reason: Option<String>,
}

/// Tooltip content for a command by ID or alias; `None` when it does not exist.
pub fn tooltip(registry: &Registry, engine: &Engine, id: &str) -> Option<Tooltip> {
    let s = registry.get(id)?;
    Some(Tooltip {
        title: s.title.clone(),
        description: s.description.clone(),
        binding: s.bindings.first().cloned(),
        disabled_reason: registry.enabled(id, engine).err(),
    })
}
