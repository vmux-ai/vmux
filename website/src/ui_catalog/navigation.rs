use dioxus::prelude::*;
use vmux_ui::components::pagination::Pagination;
use vmux_ui::components::split_pane::{SplitDirection, SplitPane};
use vmux_ui::components::tabs::{TabSpec, Tabs};
use vmux_ui::components::tree_view::{TreeNode, TreeView};

use crate::live_components::LiveFeatureComponent;

use super::ShowcaseSection;

const CODE_BREADCRUMBS: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::breadcrumb::{BreadcrumbOption, BreadcrumbSelector, BreadcrumbSeparator, Breadcrumbs};

#[component]
fn WorkspaceBreadcrumbs() -> Element {
    let mut space = use_signal(|| "pr-review".to_string());
    let mut page = use_signal(|| "git".to_string());
    let spaces = vec![BreadcrumbOption::new("pr-review", "PR Review"), BreadcrumbOption::new("personal", "Personal")];
    let pages = vec![BreadcrumbOption::new("git", "vmux://git/"), BreadcrumbOption::new("ui", "vmux://ui/")];
    rsx! {
        Breadcrumbs {
            BreadcrumbSelector { label: space(), value: space(), options: spaces, onselect: move |v| space.set(v) }
            BreadcrumbSeparator {}
            BreadcrumbSelector { label: page(), value: page(), active: true, options: pages, onselect: move |v| page.set(v) }
        }
    }
}"#;

const CODE_TABS: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::tabs::{TabSpec, Tabs};

#[component]
fn EditorTabs() -> Element {
    let mut active_tab = use_signal(|| "router".to_string());
    let tabs = vec![
        TabSpec { id: "router".into(), label: "router.rs".into(), closable: true, dirty: true, badge: None },
        TabSpec { id: "cache".into(), label: "cache.rs".into(), closable: true, dirty: false, badge: None },
    ];
    rsx! {
        Tabs {
            tabs,
            active_id: active_tab(),
            on_activate: move |id| active_tab.set(id),
        }
    }
}"#;

const CODE_TREE_VIEW: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::tree_view::{TreeNode, TreeView};

#[component]
fn CrateTree() -> Element {
    let mut expanded = use_signal(|| vec!["src".to_string()]);
    let mut selected = use_signal(|| Some("router".to_string()));
    let nodes = vec![
        TreeNode { id: "src".into(), label: "src".into(), depth: 0, has_children: true, badge: None },
        TreeNode { id: "router".into(), label: "router.rs".into(), depth: 1, has_children: false, badge: Some("M".into()) },
    ];
    rsx! {
        TreeView {
            nodes,
            expanded_ids: expanded(),
            selected_id: selected(),
            on_toggle_expand: move |id: String| {
                expanded.with_mut(|list| {
                    if let Some(pos) = list.iter().position(|item| item == &id) {
                        list.remove(pos);
                    } else {
                        list.push(id);
                    }
                });
            },
            on_select: move |id| selected.set(Some(id)),
        }
    }
}"#;

const CODE_PAGINATION: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::pagination::Pagination;

#[component]
fn CommitPagination() -> Element {
    let mut page = use_signal(|| 1usize);
    rsx! {
        Pagination {
            current_page: page(),
            total_pages: 12,
            on_page_change: move |next| page.set(next),
        }
    }
}"#;

const CODE_SPLIT_PANE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::split_pane::{SplitDirection, SplitPane};

#[component]
fn ReviewWorkspace() -> Element {
    let mut ratio = use_signal(|| 0.45_f64);
    rsx! {
        SplitPane {
            ratio: ratio(),
            direction: SplitDirection::Horizontal,
            on_ratio_change: move |next| ratio.set(next),
            on_reset: move |()| ratio.set(0.45),
            first: rsx! { div { class: "p-4", "Session" } },
            second: rsx! { div { class: "p-4", "Git Diff" } },
        }
    }
}"#;

const CODE_COMMAND_PALETTE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::command_palette::{CommandPalette, CommandPaletteItem};

#[component]
fn QuickCommands() -> Element {
    let mut query = use_signal(String::new);
    let idx = use_signal(|| 0usize);
    let mut last_command = use_signal(String::new);
    let items = vec![
        CommandPaletteItem { id: "annotate".into(), label: "Toggle Annotate Mode".into(), shortcut: Some("⌘⇧A".into()), group: Some("Workspace".into()) },
    ];
    rsx! {
        CommandPalette {
            open: true,
            query: query(),
            items,
            selected_index: idx(),
            on_query_change: move |q| query.set(q),
            on_select: move |id| last_command.set(id),
        }
    }
}"#;

#[component]
pub(super) fn NavigationLayoutSections() -> Element {
    let mut tabs = use_signal(|| {
        vec![
            TabSpec {
                id: "router".into(),
                label: "router.rs".into(),
                closable: true,
                dirty: true,
                badge: None,
            },
            TabSpec {
                id: "cache".into(),
                label: "cache.rs".into(),
                closable: true,
                dirty: false,
                badge: None,
            },
            TabSpec {
                id: "tests".into(),
                label: "integration.rs".into(),
                closable: false,
                dirty: false,
                badge: Some("4".into()),
            },
        ]
    });
    let mut active_tab = use_signal(|| "router".to_string());
    let mut expanded = use_signal(|| vec!["src".to_string(), "tests".to_string()]);
    let mut selected_node = use_signal(|| Some("router".to_string()));
    let mut page = use_signal(|| 2usize);
    let mut split_ratio = use_signal(|| 0.38_f32);

    let tree = vec![
        TreeNode {
            id: "src".into(),
            label: "src/".into(),
            badge: Some("3".into()),
            children: vec![
                TreeNode {
                    id: "main".into(),
                    label: "main.rs".into(),
                    badge: None,
                    children: Vec::new(),
                },
                TreeNode {
                    id: "router".into(),
                    label: "router.rs".into(),
                    badge: Some("M".into()),
                    children: Vec::new(),
                },
                TreeNode {
                    id: "cache".into(),
                    label: "cache.rs".into(),
                    badge: Some("M".into()),
                    children: Vec::new(),
                },
            ],
        },
        TreeNode {
            id: "tests".into(),
            label: "tests/".into(),
            badge: Some("1".into()),
            children: vec![TreeNode {
                id: "integration".into(),
                label: "integration.rs".into(),
                badge: None,
                children: Vec::new(),
            }],
        },
    ];

    rsx! {
        ShowcaseSection {
            slug: "breadcrumbs",
            category: "Navigation & Layout",
            title: "Breadcrumbs",
            description: "Interactive Space › Surface › Page header breadcrumb trail with inline dropdown selectors.",
            code: CODE_BREADCRUMBS,
            preview: rsx! {
                LiveFeatureComponent { name: "header-breadcrumb".to_string(), active_step: 0 }
            },
        }

        ShowcaseSection {
            slug: "tabs",
            category: "Navigation & Layout",
            title: "Tabs",
            description: "Scrollable document tabs with variable-width sliding active pill, Arrow/Home/End keyboard navigation, dirty indicators, and close buttons.",
            code: CODE_TABS,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "overflow-hidden rounded-xl border border-border bg-card",
                        Tabs {
                            tabs: tabs(),
                            active_id: active_tab(),
                            on_activate: move |id| active_tab.set(id),
                            on_close: move |id: String| {
                                let mut next = tabs();
                                next.retain(|tab| tab.id != id);
                                if active_tab() == id
                                    && let Some(first) = next.first()
                                {
                                    active_tab.set(first.id.clone());
                                }
                                tabs.set(next);
                            },
                        }
                        div { class: "px-4 py-5 font-mono text-xs text-muted-foreground",
                            "Active buffer: {active_tab()}"
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "tree-view",
            category: "Navigation & Layout",
            title: "TreeView",
            description: "Virtualized hierarchical tree for repositories, Knowledge folders, and Bookmarks.",
            code: CODE_TREE_VIEW,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    TreeView {
                        nodes: tree,
                        expanded_ids: expanded(),
                        selected_id: selected_node(),
                        viewport_height: 190.0,
                        on_toggle_expand: move |id: String| {
                            let mut next = expanded();
                            if let Some(pos) = next.iter().position(|x| x == &id) {
                                next.remove(pos);
                            } else {
                                next.push(id);
                            }
                            expanded.set(next);
                        },
                        on_select: move |id| selected_node.set(Some(id)),
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "pagination",
            category: "Navigation & Layout",
            title: "Pagination",
            description: "Windowed page controls for tables, commit histories, and query results.",
            code: CODE_PAGINATION,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    Pagination {
                        current_page: page(),
                        total_pages: 12,
                        on_page_change: move |next| page.set(next),
                    }
                    span { class: "font-mono text-xs text-text-faint", "page {page()} / 12" }
                }
            },
        }

        ShowcaseSection {
            slug: "split-pane",
            category: "Navigation & Layout",
            title: "SplitPane",
            description: "Keyboard-resizable split container backed by `vmux_ecs::SplitPlugin` (focus the divider and press ArrowLeft/ArrowRight or double-click to reset).",
            code: CODE_SPLIT_PANE,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "h-40 overflow-hidden rounded-xl border border-border bg-card",
                        SplitPane {
                            ratio: split_ratio(),
                            direction: SplitDirection::Horizontal,
                            on_ratio_change: move |next| split_ratio.set(next),
                            on_reset: move |()| split_ratio.set(0.38),
                            first: rsx! {
                                div { class: "flex h-full flex-col justify-between bg-surface-subtle p-3.5 text-xs",
                                    span { class: "font-medium text-foreground", "Sidebar" }
                                    span { class: "font-mono text-[11px] text-muted-foreground", "{(split_ratio() * 100.0).round() as i32}%" }
                                }
                            },
                            second: rsx! {
                                div { class: "flex h-full flex-col justify-between p-3.5 text-xs",
                                    span { class: "font-medium text-foreground", "Workspace" }
                                    span { class: "font-mono text-[11px] text-muted-foreground", "{((1.0 - split_ratio()) * 100.0).round() as i32}%" }
                                }
                            },
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "command-palette",
            category: "Navigation & Layout",
            title: "CommandPalette",
            description: "Keyboard-first fuzzy command bar with highlighted match spans, section labels, and shortcut hints.",
            code: CODE_COMMAND_PALETTE,
            preview: rsx! {
                LiveFeatureComponent { name: "command-bar".to_string(), active_step: 0 }
            },
        }
    }
}
