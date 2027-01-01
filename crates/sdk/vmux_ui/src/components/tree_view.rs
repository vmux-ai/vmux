use crate::cn::cn;
use crate::components::virtual_list::{
    VirtualList, VirtualListRow, VirtualRange, VirtualScrollAlign,
};
use crate::i18n::{CharacterDirection, CurrentLocale, Locale, translate};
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

#[component]
pub fn TreeView(
    nodes: Vec<TreeNode>,
    expanded_ids: Vec<String>,
    #[props(default)] selected_id: Option<String>,
    on_toggle_expand: EventHandler<String>,
    #[props(default)] on_select: Option<EventHandler<String>>,
    #[props(default)] on_activate: Option<EventHandler<String>>,
    #[props(default = 30.0)] row_height: f64,
    #[props(default = 300.0)] viewport_height: f64,
    #[props(default = 4)] overscan: usize,
    #[props(default)] has_more: bool,
    #[props(default)] loading_more: bool,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
    #[props(default)] on_range_change: Option<EventHandler<VirtualRange>>,
    #[props(default)] sticky_indices: Vec<usize>,
    #[props(default)] class: String,
) -> Element {
    let mut rows = Vec::new();
    let mut stack: Vec<(&TreeNode, usize)> = Vec::new();
    for node in nodes.iter().rev() {
        stack.push((node, 0));
    }
    while let Some((node, depth)) = stack.pop() {
        let has_children = !node.children.is_empty();
        let expanded = has_children && expanded_ids.iter().any(|id| id == &node.id);
        rows.push(FlatTreeRow {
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
    rsx! {
        VirtualTree {
            rows,
            selected_id,
            on_toggle_expand,
            on_select,
            on_activate,
            row_height,
            viewport_height,
            overscan,
            has_more,
            loading_more,
            on_load_more,
            on_range_change,
            sticky_indices,
            class,
        }
    }
}

#[component]
pub fn VirtualTree(
    rows: Vec<FlatTreeRow>,
    #[props(default)] selected_id: Option<String>,
    on_toggle_expand: EventHandler<String>,
    #[props(default)] on_select: Option<EventHandler<String>>,
    #[props(default)] on_activate: Option<EventHandler<String>>,
    #[props(default)] render_row: Option<Callback<(VirtualListRow, FlatTreeRow), Element>>,
    #[props(default = 30.0)] row_height: f64,
    #[props(default = 300.0)] viewport_height: f64,
    #[props(default = 4)] overscan: usize,
    #[props(default)] has_more: bool,
    #[props(default)] loading_more: bool,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
    #[props(default)] on_range_change: Option<EventHandler<VirtualRange>>,
    #[props(default)] sticky_indices: Vec<usize>,
    #[props(default)] class: String,
) -> Element {
    let row_count = rows.len();
    let selected_index = selected_id
        .as_deref()
        .and_then(|id| rows.iter().position(|row| row.id == id));
    let pinned_indices = selected_index.into_iter().collect::<Vec<_>>();
    let nav_rows: Vec<(String, bool, bool)> = rows
        .iter()
        .map(|row| (row.id.clone(), row.has_children, row.expanded))
        .collect();
    let key_selected_id = selected_id.clone();
    let empty = rsx! {
        div { class: "px-3 py-8 text-center text-ui-xs text-muted-foreground",
            {translate("tree-view-empty")}
        }
    };

    rsx! {
        div {
            role: "tree",
            tabindex: "0",
            "data-vmux-tree-view": "",
            "data-vmux-tree-rows": "{row_count}",
            class: cn(["overflow-hidden rounded-lg bg-card ring-1 ring-border-subtle focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45", class.as_str()]),
            onkeydown: move |event: KeyboardEvent| {
                if nav_rows.is_empty() {
                    return;
                }
                let current_idx = key_selected_id
                    .as_deref()
                    .and_then(|id| nav_rows.iter().position(|(row_id, _, _)| row_id == id));
                match event.key() {
                    Key::ArrowDown => {
                        event.prevent_default();
                        let next = current_idx.map_or(0, |idx| (idx + 1).min(nav_rows.len() - 1));
                        if let Some(handler) = on_select {
                            handler.call(nav_rows[next].0.clone());
                        }
                    }
                    Key::ArrowUp => {
                        event.prevent_default();
                        let next = current_idx.map_or(nav_rows.len() - 1, |idx| idx.saturating_sub(1));
                        if let Some(handler) = on_select {
                            handler.call(nav_rows[next].0.clone());
                        }
                    }
                    Key::Home => {
                        event.prevent_default();
                        if let Some(handler) = on_select {
                            handler.call(nav_rows[0].0.clone());
                        }
                    }
                    Key::End => {
                        event.prevent_default();
                        if let Some(handler) = on_select {
                            handler.call(nav_rows[nav_rows.len() - 1].0.clone());
                        }
                    }
                    Key::Enter => {
                        if let Some(idx) = current_idx {
                            event.prevent_default();
                            if let Some(handler) = on_activate {
                                handler.call(nav_rows[idx].0.clone());
                            } else if nav_rows[idx].1 {
                                on_toggle_expand.call(nav_rows[idx].0.clone());
                            }
                        }
                    }
                    Key::ArrowRight | Key::ArrowLeft => {
                        let is_rtl = CharacterDirection::from(&Locale::from(CurrentLocale))
                            == unic_langid::CharacterDirection::RTL;
                        let expand_key = if is_rtl {
                            Key::ArrowLeft
                        } else {
                            Key::ArrowRight
                        };
                        if let Some(idx) = current_idx {
                            let (id, has_children, expanded) = &nav_rows[idx];
                            if event.key() == expand_key {
                                if *has_children && !*expanded {
                                    event.prevent_default();
                                    on_toggle_expand.call(id.clone());
                                } else if *has_children && idx + 1 < nav_rows.len() {
                                    event.prevent_default();
                                    if let Some(handler) = on_select {
                                        handler.call(nav_rows[idx + 1].0.clone());
                                    }
                                }
                            } else if *has_children && *expanded {
                                event.prevent_default();
                                on_toggle_expand.call(id.clone());
                            }
                        }
                    }
                    _ => {}
                }
            },
            VirtualList {
                item_count: row_count,
                item_height: row_height,
                viewport_height,
                overscan,
                scroll_to_index: selected_index,
                scroll_align: VirtualScrollAlign::Auto,
                pinned_indices,
                sticky_indices,
                has_more,
                loading_more,
                on_load_more,
                on_range_change,
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(row) = rows.get(vrow.index) else {
                        return rsx! {};
                    };
                    if let Some(custom) = render_row {
                        return custom.call((vrow, row.clone()));
                    }
                    let is_selected = selected_id.as_deref() == Some(row.id.as_str());
                    let toggle_id = row.id.clone();
                    let select_id = row.id.clone();
                    let activate_id = row.id.clone();
                    let indent_px = 12 + row.depth.saturating_mul(16);
                    let level = row.depth.saturating_add(1);
                    rsx! {
                        div {
                            role: "treeitem",
                            aria_level: "{level}",
                            aria_setsize: "{row_count}",
                            aria_posinset: "{vrow.index + 1}",
                            aria_expanded: if row.has_children { Some(row.expanded) } else { None },
                            aria_selected: is_selected,
                            style: "height: {vrow.height}px; padding-inline-start: {indent_px}px;",
                            class: if is_selected {
                                "flex cursor-pointer select-none items-center gap-1.5 bg-surface-hover pe-3 text-ui-xs font-medium text-foreground transition-colors duration-150"
                            } else {
                                "flex cursor-pointer select-none items-center gap-1.5 pe-3 text-ui-xs text-foreground-secondary transition-colors duration-150 hover:bg-surface-subtle"
                            },
                            onclick: move |_| {
                                if let Some(handler) = on_select {
                                    handler.call(select_id.clone());
                                }
                            },
                            ondoubleclick: move |_| {
                                if let Some(handler) = on_activate {
                                    handler.call(activate_id.clone());
                                }
                            },
                            if row.has_children {
                                button {
                                    r#type: "button",
                                    aria_label: translate("tree-view-toggle"),
                                    class: "inline-flex size-4 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors duration-150 hover:bg-surface-hover hover:text-foreground",
                                    onclick: move |event: MouseEvent| {
                                        event.stop_propagation();
                                        on_toggle_expand.call(toggle_id.clone());
                                    },
                                    LineIconView {
                                        icon: LineIcon::ChevronRight,
                                        class: if row.expanded {
                                            "size-3 rotate-90 transition-transform duration-150 ease-out motion-reduce:transition-none".to_string()
                                        } else {
                                            "size-3 transition-transform duration-150 ease-out rtl:rotate-180 motion-reduce:transition-none".to_string()
                                        },
                                    }
                                }
                            } else {
                                span { class: "inline-block size-4 shrink-0" }
                            }
                            span { class: "min-w-0 flex-1 truncate", "{row.label}" }
                            if let Some(badge) = &row.badge {
                                span { class: "shrink-0 rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground", "{badge}" }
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

    #[component]
    fn TreeViewExpandProbe(nodes: Vec<TreeNode>, expanded_ids: Vec<String>) -> Element {
        rsx! {
            TreeView {
                nodes,
                expanded_ids,
                on_toggle_expand: move |_| {},
            }
        }
    }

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

        let mut collapsed = VirtualDom::new_with_props(
            TreeViewExpandProbe,
            TreeViewExpandProbeProps {
                nodes: tree.clone(),
                expanded_ids: Vec::new(),
            },
        );
        collapsed.rebuild_in_place();
        let html = dioxus_ssr::render(&collapsed);
        assert!(html.contains("data-vmux-tree-rows=\"1\""), "{html}");

        let mut root_only = VirtualDom::new_with_props(
            TreeViewExpandProbe,
            TreeViewExpandProbeProps {
                nodes: tree.clone(),
                expanded_ids: vec!["root".into()],
            },
        );
        root_only.rebuild_in_place();
        let html = dioxus_ssr::render(&root_only);
        assert!(html.contains("data-vmux-tree-rows=\"3\""), "{html}");
        assert!(html.contains("aria-level=\"2\""), "{html}");
        assert!(!html.contains("A1"), "{html}");

        let mut deep = VirtualDom::new_with_props(
            TreeViewExpandProbe,
            TreeViewExpandProbeProps {
                nodes: tree,
                expanded_ids: vec!["root".into(), "a".into()],
            },
        );
        deep.rebuild_in_place();
        let html = dioxus_ssr::render(&deep);
        assert!(html.contains("data-vmux-tree-rows=\"4\""), "{html}");
        assert!(html.contains("aria-level=\"3\""), "{html}");
        assert!(html.contains("A1"), "{html}");
    }

    #[component]
    fn VirtualTreeAriaProbe() -> Element {
        let rows: Vec<FlatTreeRow> = (0..40)
            .map(|i| FlatTreeRow {
                id: format!("node-{i}"),
                label: format!("Node {i}"),
                badge: None,
                depth: i % 3,
                has_children: i % 5 == 0,
                expanded: false,
            })
            .collect();
        rsx! {
            VirtualTree {
                rows,
                selected_id: Some("node-35".to_string()),
                row_height: 30.0,
                viewport_height: 90.0,
                overscan: 1,
                on_toggle_expand: move |_| {},
            }
        }
    }

    #[test]
    fn virtual_tree_pins_selected_row_and_emits_tree_aria_attributes() {
        let mut dom = VirtualDom::new(VirtualTreeAriaProbe);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        assert!(html.contains("role=\"tree\""), "{html}");
        assert!(html.contains("role=\"treeitem\""), "{html}");
        assert!(html.contains("aria-setsize=\"40\""), "{html}");
        assert!(html.contains("aria-posinset=\"36\""), "{html}");
        assert!(
            html.contains("aria-selected=true") || html.contains("aria-selected=\"true\""),
            "{html}"
        );
        assert!(html.contains("Node 35"), "{html}");
    }
}
