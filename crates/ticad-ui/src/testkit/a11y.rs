//! Accessibility audit of the published AccessKit tree (T5.016, ARCH_UI_011, UIG-131).
//!
//! Only what the tree publishes is read, so the audit sees what a screen reader sees.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

use egui::accesskit::{Action, Node, NodeId, Role};

use super::UiTestKit;

/// What is wrong with an interactive node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A11yProblem {
    /// The node takes input but its role does not say what kind of control it is.
    MissingRole,
    /// The node has no accessible name.
    MissingName,
    /// Another interactive node in the same window has the same name.
    DuplicateName,
    /// A check box, radio button or switch does not publish whether it is checked.
    MissingChecked,
    /// A combo box or disclosure control does not publish whether it is expanded.
    MissingExpanded,
    /// The node takes no input and is not marked disabled.
    MissingDisabled,
    /// A text field, combo box, spin button or slider does not publish its value.
    MissingValue,
}

/// One problem with one node.
#[derive(Debug, Clone, PartialEq)]
pub struct A11yFinding {
    pub problem: A11yProblem,
    pub id: NodeId,
    pub role: Role,
    pub name: Option<String>,
    pub bounds: Option<egui::Rect>,
}

impl fmt::Display for A11yFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {:?} {:?}", self.problem, self.role, self.name)?;
        if let Some(r) = self.bounds {
            write!(
                f,
                " at ({:.0},{:.0})-({:.0},{:.0})",
                r.min.x, r.min.y, r.max.x, r.max.y
            )?;
        }
        Ok(())
    }
}

/// Roles of controls the user operates.
fn is_control_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::DefaultButton
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Link
            | Role::Tab
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::ListBoxOption
            | Role::MenuListOption
            | Role::TreeItem
            | Role::ColorWell
            | Role::DisclosureTriangle
    ) || has_value_role(role)
}

/// Roles of controls that hold a value.
fn has_value_role(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PasswordInput
            | Role::PhoneNumberInput
            | Role::UrlInput
            | Role::DateInput
            | Role::ComboBox
            | Role::EditableComboBox
            | Role::SpinButton
            | Role::Slider
    )
}

/// Roles that tell a screen reader nothing about what an operable node is.
fn is_vague_role(role: Role) -> bool {
    matches!(role, Role::Unknown | Role::GenericContainer | Role::Label)
}

/// Whether the user can operate the node. Selectable static text publishes `Click` (to select
/// it) but cannot be focused, so a click alone does not make a label a control.
fn takes_input(node: &Node) -> bool {
    if node.supports_action(Action::Click) && node.role() != Role::Label {
        return true;
    }
    [
        Action::Focus,
        Action::SetValue,
        Action::Increment,
        Action::Decrement,
        Action::Expand,
        Action::Collapse,
    ]
    .into_iter()
    .any(|a| node.supports_action(a))
}

impl UiTestKit {
    /// Audit every interactive node of the current AccessKit tree (UIG-131). Findings are in
    /// tree order, breadth first, with the duplicate names last.
    pub fn audit_accessibility(&self) -> Vec<A11yFinding> {
        match self.tree.root {
            Some(root) => audit(root, &self.tree.nodes),
            None => Vec::new(),
        }
    }
}

/// The accessible name: the node's own label, else the text of the nodes that label it.
fn accessible_name(node: &Node, nodes: &HashMap<NodeId, Node>) -> Option<String> {
    let text = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    // A label publishes its text as its value.
    let own = text(node.label()).or_else(|| match node.role() {
        Role::Label => text(node.value()),
        _ => None,
    });
    own.or_else(|| {
        let joined = node
            .labelled_by()
            .iter()
            .filter_map(|id| nodes.get(id))
            .filter_map(|n| text(n.label()).or_else(|| text(n.value())))
            .collect::<Vec<_>>()
            .join(" ");
        text(Some(&joined))
    })
}

fn audit(root: NodeId, nodes: &HashMap<NodeId, Node>) -> Vec<A11yFinding> {
    let mut findings = Vec::new();
    // Interactive named nodes, with the window each belongs to.
    let mut named: Vec<(NodeId, A11yFinding)> = Vec::new();
    let mut visited = HashSet::from([root]);
    let mut queue = VecDeque::from([(root, root)]);

    while let Some((id, window)) = queue.pop_front() {
        let Some(node) = nodes.get(&id) else {
            continue;
        };
        if node.is_hidden() {
            continue;
        }
        let role = node.role();
        let window = match role {
            Role::Window | Role::Dialog | Role::AlertDialog => id,
            _ => window,
        };
        for &child in node.children() {
            if visited.insert(child) {
                queue.push_back((child, window));
            }
        }

        // The window itself is not a control.
        if id == root || !(is_control_role(role) || takes_input(node)) {
            continue;
        }
        let name = accessible_name(node, nodes);
        let finding = |problem| A11yFinding {
            problem,
            id,
            role,
            name: name.clone(),
            bounds: node.bounds().map(|b| {
                egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                )
            }),
        };

        if is_vague_role(role) {
            findings.push(finding(A11yProblem::MissingRole));
        }
        if name.is_none() {
            findings.push(finding(A11yProblem::MissingName));
        } else {
            named.push((window, finding(A11yProblem::DuplicateName)));
        }
        let checkable = matches!(
            role,
            Role::CheckBox
                | Role::RadioButton
                | Role::Switch
                | Role::MenuItemCheckBox
                | Role::MenuItemRadio
        );
        if checkable && node.toggled().is_none() {
            findings.push(finding(A11yProblem::MissingChecked));
        }
        let expandable = matches!(
            role,
            Role::ComboBox | Role::EditableComboBox | Role::DisclosureTriangle
        ) || node.has_popup().is_some();
        if expandable && node.is_expanded().is_none() {
            findings.push(finding(A11yProblem::MissingExpanded));
        }
        if !node.is_disabled() && !takes_input(node) {
            findings.push(finding(A11yProblem::MissingDisabled));
        }
        if has_value_role(role) && node.value().is_none() && node.numeric_value().is_none() {
            findings.push(finding(A11yProblem::MissingValue));
        }
    }

    let mut uses: HashMap<(NodeId, &str), usize> = HashMap::new();
    for (window, f) in &named {
        *uses.entry((*window, f.name.as_deref().unwrap_or(""))).or_default() += 1;
    }
    findings.extend(
        named
            .iter()
            .filter(|(window, f)| uses[&(*window, f.name.as_deref().unwrap_or(""))] > 1)
            .map(|(_, f)| f.clone()),
    );
    findings
}
