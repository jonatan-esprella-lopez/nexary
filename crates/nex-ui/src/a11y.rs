#![forbid(unsafe_code)]

//! Native OS accessibility bridge (`NX-016`, WCAG 2.2 AA) translating `nex_ui_ir::SemanticsTree`
//! into `accesskit::TreeUpdate` for Windows UI Automation, macOS NSAccessibility, and Linux AT-SPI.

use accesskit::{
    Action, ActionData, ActionRequest, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo,
    TreeUpdate,
};
use nex_ui_ir::{SemanticNode, SemanticRole, SemanticsTree};

/// High-level UI intent decoded from a native OS `accesskit::ActionRequest` (Narrator/NVDA/VoiceOver/Orca).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A11yAction {
    Focus(String),
    Click { key: String, action_id: String },
    SetText { key: String, value: String },
}

/// Resolves an OS `ActionRequest` against the current `SemanticsTree`.
pub fn resolve_action(tree: &SemanticsTree, req: &ActionRequest) -> Option<A11yAction> {
    if req.target_node.0 < 2 {
        return None;
    }
    let idx = (req.target_node.0 - 2) as usize;
    let sem = tree.nodes.get(idx)?;
    if !sem.enabled {
        return None;
    }
    match req.action {
        Action::Focus if sem.focusable => Some(A11yAction::Focus(sem.key.clone())),
        Action::Click => sem.action_id.as_ref().map(|aid| A11yAction::Click {
            key: sem.key.clone(),
            action_id: aid.clone(),
        }),
        Action::SetValue if sem.role == SemanticRole::TextInput => {
            if let Some(ActionData::Value(val)) = &req.data {
                Some(A11yAction::SetText {
                    key: sem.key.clone(),
                    value: val.to_string(),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Deterministic root node identifier for an AccessKit window tree.
pub const ROOT_NODE_ID: NodeId = NodeId(1);

/// Maps a `nex_ui_ir::SemanticRole` onto its corresponding `accesskit::Role`.
pub fn map_role(role: SemanticRole) -> Role {
    match role {
        SemanticRole::Window => Role::Window,
        SemanticRole::Heading => Role::Heading,
        SemanticRole::Text => Role::Label,
        SemanticRole::Button => Role::Button,
        SemanticRole::TextInput => Role::TextInput,
        SemanticRole::CheckBox => Role::CheckBox,
        SemanticRole::Switch => Role::Switch,
        SemanticRole::Slider => Role::Slider,
        SemanticRole::TabList => Role::TabList,
        SemanticRole::Tab => Role::Tab,
        SemanticRole::ComboBox => Role::ComboBox,
        SemanticRole::Alert => Role::Alert,
        SemanticRole::Status => Role::Status,
        SemanticRole::ProgressBar => Role::ProgressIndicator,
        SemanticRole::Group => Role::Group,
        SemanticRole::List => Role::List,
        SemanticRole::ListItem => Role::ListItem,
        SemanticRole::Table => Role::Table,
        SemanticRole::Row => Role::Row,
        SemanticRole::Cell => Role::Cell,
        SemanticRole::Code => Role::Code,
        SemanticRole::ToggleButton => Role::Button,
        SemanticRole::Dialog => Role::Dialog,
        SemanticRole::Disclosure => Role::Button,
        SemanticRole::Navigation => Role::Navigation,
        SemanticRole::Tree => Role::Tree,
        SemanticRole::TreeItem => Role::TreeItem,
        SemanticRole::RadioButton => Role::RadioButton,
    }
}

/// Returns `true` when an AccessKit node is explicitly disabled.
pub fn is_disabled(node: &Node) -> bool {
    node.is_disabled()
}

/// Returns `true` when an AccessKit disclosure/accordion node reports `expanded == true`.
pub fn is_expanded(node: &Node) -> bool {
    node.is_expanded() == Some(true)
}

/// Returns `true` when an AccessKit node reports `Toggled::True`.
pub fn is_toggled_true(node: &Node) -> bool {
    node.toggled() == Some(Toggled::True)
}

/// Returns `true` when an AccessKit node reports `Toggled::False`.
pub fn is_toggled_false(node: &Node) -> bool {
    node.toggled() == Some(Toggled::False)
}

/// Returns `true` when an AccessKit tab/option node reports `selected == true`.
pub fn is_selected(node: &Node) -> bool {
    node.is_selected() == Some(true)
}

/// Stable deterministic `NodeId` from a widget's index (1-based; 1 is reserved for `ROOT_NODE_ID`).
fn child_node_id(idx: usize) -> NodeId {
    NodeId((idx as u64) + 2)
}

/// Converts a `nex_ui_ir::SemanticsTree` and window title into a complete `accesskit::TreeUpdate`.
pub fn build_tree_update(title: &str, tree: &SemanticsTree) -> TreeUpdate {
    let mut nodes: Vec<(NodeId, Node)> = Vec::with_capacity(tree.nodes.len() + 1);
    let mut child_ids: Vec<NodeId> = Vec::with_capacity(tree.nodes.len());
    let mut focus_id = ROOT_NODE_ID;

    for (idx, sem) in tree.nodes.iter().enumerate() {
        let id = child_node_id(idx);
        child_ids.push(id);
        if sem.focused {
            focus_id = id;
        }
        nodes.push((id, convert_node(sem)));
    }

    let mut root = Node::new(Role::Window);
    root.set_label(title.to_string());
    root.set_children(child_ids);
    nodes.insert(0, (ROOT_NODE_ID, root));

    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(ROOT_NODE_ID)),
        tree_id: TreeId::ROOT,
        focus: focus_id,
    }
}

fn convert_node(sem: &SemanticNode) -> Node {
    let mut node = Node::new(map_role(sem.role));
    node.set_label(sem.name.clone());
    if let Some(ref val) = sem.value {
        node.set_value(val.clone());
    }
    if matches!(
        sem.role,
        SemanticRole::CheckBox | SemanticRole::Switch | SemanticRole::ToggleButton
    ) {
        node.set_toggled(if sem.value.as_deref() == Some("true") {
            Toggled::True
        } else {
            Toggled::False
        });
    }
    if matches!(sem.role, SemanticRole::Tab | SemanticRole::TreeItem) {
        node.set_selected(sem.value.as_deref() == Some("selected"));
    }
    if sem.role == SemanticRole::Disclosure {
        node.set_expanded(sem.value.as_deref() == Some("true"));
    }
    if sem.role == SemanticRole::Alert {
        node.set_live(Live::Assertive);
    } else if sem.role == SemanticRole::Status {
        node.set_live(Live::Polite);
    }
    node.set_bounds(Rect {
        x0: sem.bounds.x as f64,
        y0: sem.bounds.y as f64,
        x1: (sem.bounds.x + sem.bounds.w) as f64,
        y1: (sem.bounds.y + sem.bounds.h) as f64,
    });
    if !sem.enabled {
        node.set_disabled();
    }
    if sem.focusable && sem.enabled {
        node.add_action(Action::Focus);
    }
    if sem.action_id.is_some() && sem.enabled {
        node.add_action(Action::Click);
    }
    if sem.role == SemanticRole::TextInput && sem.enabled {
        node.add_action(Action::SetValue);
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_ui_ir::Rect as UiRect;

    #[test]
    fn converts_semantics_tree_to_valid_accesskit_tree_update() {
        let sem = SemanticsTree {
            reverse_actions: Default::default(),
            nodes: vec![
                SemanticNode {
                    key: "h".to_string(),
                    role: SemanticRole::Heading,
                    name: "Inventario".to_string(),
                    value: None,
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: UiRect {
                        x: 16.0,
                        y: 16.0,
                        w: 400.0,
                        h: 32.0,
                    },
                    action_id: None,
                },
                SemanticNode {
                    key: "btn_add".to_string(),
                    role: SemanticRole::Button,
                    name: "+1 Agregar".to_string(),
                    value: None,
                    focusable: true,
                    focused: true,
                    enabled: true,
                    bounds: UiRect {
                        x: 16.0,
                        y: 60.0,
                        w: 140.0,
                        h: 40.0,
                    },
                    action_id: Some("add".to_string()),
                },
                SemanticNode {
                    key: "search".to_string(),
                    role: SemanticRole::TextInput,
                    name: "Buscar".to_string(),
                    value: Some("SKU-1".to_string()),
                    focusable: true,
                    focused: false,
                    enabled: true,
                    bounds: UiRect {
                        x: 16.0,
                        y: 112.0,
                        w: 240.0,
                        h: 36.0,
                    },
                    action_id: None,
                },
            ],
        };

        let update = build_tree_update("NEXARY Inventario", &sem);
        assert_eq!(update.nodes.len(), 4);
        assert_eq!(update.tree.expect("tree").root, ROOT_NODE_ID);
        assert_eq!(update.focus, child_node_id(1));

        let (_, root) = &update.nodes[0];
        assert_eq!(root.role(), Role::Window);
        assert_eq!(root.label(), Some("NEXARY Inventario"));
        assert_eq!(root.children().len(), 3);

        let (_, btn) = &update.nodes[2];
        assert_eq!(btn.role(), Role::Button);
        assert!(btn.supports_action(Action::Click));
        assert!(btn.supports_action(Action::Focus));

        let (_, input) = &update.nodes[3];
        assert_eq!(input.role(), Role::TextInput);
        assert_eq!(input.value(), Some("SKU-1"));
        assert!(input.supports_action(Action::SetValue));

        // Verify OS screen-reader ActionRequest resolution (Click, Focus, SetValue)
        let click_req = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: child_node_id(1),
            data: None,
        };
        assert_eq!(
            resolve_action(&sem, &click_req),
            Some(A11yAction::Click {
                key: "btn_add".to_string(),
                action_id: "add".to_string(),
            })
        );

        let set_val_req = ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: child_node_id(2),
            data: Some(ActionData::Value("SKU-99".into())),
        };
        assert_eq!(
            resolve_action(&sem, &set_val_req),
            Some(A11yAction::SetText {
                key: "search".to_string(),
                value: "SKU-99".to_string(),
            })
        );
    }
}
