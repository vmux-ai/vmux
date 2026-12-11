use crate::cn::cn;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub id: String,
    pub label: String,
    pub badge: Option<String>,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatTreeRow {
    pub id: String,
    pub label: String,
    pub badge: Option<String>,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
}

impl FlatTreeRow {
    pub fn flatten(nodes: &[TreeNode], expanded_ids: &[String]) -> Vec<Self> {
        let mut out = Vec::new();
        let mut stack: Vec<(&TreeNode, usize)> = Vec::new();
        for node in nodes.iter().rev() {
            stack.push((node, 0));
        }
        while let Some((node, depth)) = stack.pop() {
            let has_children = !node.children.is_empty();
            let expanded = has_children && expanded_ids.iter().any(|id| id == &node.id);
            out.push(Self {
                id: node.id.clone(),
                label: node.label.clone(),
                badge: node.badge.clone(),
                depth,
                has_children,
                expanded,
            });
            if expanded {
                for child in node.children.iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        out
    }
}

#[component]
pub fn TreeView(
    nodes: Vec<TreeNode>,
    expanded_ids: Vec<String>,
    #[props(default)] selected_id: Option<String>,
    on_toggle_expand: EventHandler<String>,
    #[props(default)] on_select: Option<EventHandler<String>>,
    #[props(default = 30.0)] row_height: f64,
    #[props(default = 300.0)] viewport_height: f64,
    #[props(default)] class: String,
) -> Element {
    let rows = FlatTreeRow::flatten(&nodes, &expanded_ids);
    let row_count = rows.len();
    let empty = rsx! {
        div { class: "px-3 py-8 text-center text-ui-xs text-muted-foreground",
            {translate("tree-view-empty")}
        }
    };

    rsx! {
        div {
            role: "tree",
            "data-vmux-tree-view": "",
            "data-vmux-tree-rows": "{row_count}",
            class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border/70", class.as_str()]),
            VirtualList {
                item_count: row_count,
                item_height: row_height,
                viewport_height,
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(row) = rows.get(vrow.index) else {
                        return rsx! {};
                    };
                    let is_selected = selected_id.as_deref() == Some(row.id.as_str());
                    let toggle_id = row.id.clone();
                    let select_id = row.id.clone();
                    let indent_px = 12 + row.depth.saturating_mul(16);
                    rsx! {
                        div {
                            role: "treeitem",
                            aria_expanded: if row.has_children { Some(row.expanded) } else { None },
                            aria_selected: is_selected,
                            style: "height: {vrow.height}px; padding-left: {indent_px}px;",
                            class: if is_selected {
                                "flex cursor-pointer select-none items-center gap-1.5 bg-foreground/[0.07] pr-3 text-ui-xs font-medium text-foreground transition-colors duration-150"
                            } else {
                                "flex cursor-pointer select-none items-center gap-1.5 pr-3 text-ui-xs text-foreground/90 transition-colors duration-150 hover:bg-foreground/[0.04]"
                            },
                            onclick: move |_| {
                                if let Some(handler) = on_select {
                                    handler.call(select_id.clone());
                                }
                            },
                            if row.has_children {
                                button {
                                    r#type: "button",
                                    aria_label: translate("tree-view-toggle"),
                                    class: "inline-flex size-4 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors duration-150 hover:bg-foreground/[0.08] hover:text-foreground",
                                    onclick: move |event: MouseEvent| {
                                        event.stop_propagation();
                                        on_toggle_expand.call(toggle_id.clone());
                                    },
                                    LineIconView {
                                        icon: LineIcon::ChevronRight,
                                        class: if row.expanded {
                                            "size-3 rotate-90 transition-transform duration-150 ease-out motion-reduce:transition-none".to_string()
                                        } else {
                                            "size-3 transition-transform duration-150 ease-out motion-reduce:transition-none".to_string()
                                        },
                                    }
                                }
                            } else {
                                span { class: "inline-block size-4 shrink-0" }
                            }
                            span { class: "min-w-0 flex-1 truncate", "{row.label}" }
                            if let Some(badge) = &row.badge {
                                span { class: "shrink-0 rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground", "{badge}" }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_tree_row_expands_only_listed_branch_ids() {
        let tree = vec![TreeNode {
            id: "root".into(),
            label: "Root".into(),
            badge: None,
            children: vec![
                TreeNode {
                    id: "a".into(),
                    label: "A".into(),
                    badge: None,
                    children: vec![TreeNode {
                        id: "a1".into(),
                        label: "A1".into(),
                        badge: None,
                        children: Vec::new(),
                    }],
                },
                TreeNode {
                    id: "b".into(),
                    label: "B".into(),
                    badge: None,
                    children: Vec::new(),
                },
            ],
        }];

        let collapsed = FlatTreeRow::flatten(&tree, &[]);
        assert_eq!(collapsed.len(), 1);

        let root_only = FlatTreeRow::flatten(&tree, &["root".into()]);
        assert_eq!(
            root_only
                .iter()
                .map(|r| (r.id.as_str(), r.depth))
                .collect::<Vec<_>>(),
            vec![("root", 0), ("a", 1), ("b", 1)]
        );

        let deep = FlatTreeRow::flatten(&tree, &["root".into(), "a".into()]);
        assert_eq!(
            deep.iter()
                .map(|r| (r.id.as_str(), r.depth))
                .collect::<Vec<_>>(),
            vec![("root", 0), ("a", 1), ("a1", 2), ("b", 1)]
        );
    }
}
