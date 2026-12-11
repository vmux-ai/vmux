use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::error_state::{EmptyState, ErrorState};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::pagination::Pagination;
use vmux_ui::components::tabs::{TabSpec, Tabs};
use vmux_ui::components::tree_view::{TreeNode, TreeView};
use vmux_ui::icon::LineIcon;

use crate::live_components::LiveFeatureComponent;

use super::ShowcaseSection;

const CODE_BREADCRUMBS: &str = r#"use vmux_ui::components::breadcrumb::{Breadcrumbs, BreadcrumbSelector, BreadcrumbSeparator};

rsx! {
    Breadcrumbs {
        BreadcrumbSelector { label: space(), value: space(), options: spaces, onselect: move |v| space.set(v) }
        BreadcrumbSeparator {}
        BreadcrumbSelector { label: page(), value: page(), active: true, options: pages, onselect: move |v| page.set(v) }
    }
}"#;

const CODE_TABS: &str = r#"use vmux_ui::components::tabs::{TabSpec, Tabs};

rsx! {
    Tabs {
        tabs,
        active_id: active_tab(),
        on_activate: move |id| active_tab.set(id),
    }
}"#;

const CODE_TREE_VIEW: &str = r#"use vmux_ui::components::tree_view::{TreeNode, TreeView};

rsx! {
    TreeView {
        nodes,
        expanded_ids: expanded(),
        selected_id: selected(),
        on_toggle_expand: move |id| toggle(id),
        on_select: move |id| selected.set(Some(id)),
    }
}"#;

const CODE_PAGINATION: &str = r#"use vmux_ui::components::pagination::Pagination;

rsx! {
    Pagination {
        current_page: page(),
        total_pages: 12,
        on_page_change: move |next| page.set(next),
    }
}"#;

const CODE_COMMAND_PALETTE: &str = r#"use vmux_ui::components::command_palette::{CommandPalette, CommandPaletteItem};

rsx! {
    CommandPalette {
        open: true,
        query: query(),
        items,
        selected_index: idx(),
        on_query_change: move |q| query.set(q),
        on_select: move |id| run(id),
    }
}"#;

const CODE_NOTICE: &str = r#"use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::error_state::EmptyState;

rsx! {
    Notice { kind: NoticeKind::Info, message: "Linux VM ready on localhost:8080".into() }
    EmptyState { title: "No matching notes".into(), detail: "Try a broader filter.".into() }
}"#;

#[component]
pub(super) fn NavigationFeedbackSections() -> Element {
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
    let mut notice_kind = use_signal(|| NoticeKind::Info);
    let mut retry_count = use_signal(|| 0usize);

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
            category: "Navigation",
            title: "Breadcrumbs",
            description: "Interactive Space › Surface › Page header breadcrumb trail with inline dropdown selectors.",
            code: CODE_BREADCRUMBS,
            preview: rsx! {
                LiveFeatureComponent { name: "header-breadcrumb".to_string(), active_step: 0 }
            },
        }

        ShowcaseSection {
            slug: "tabs",
            category: "Navigation",
            title: "Tabs",
            description: "Scrollable document and workspace tabs supporting dirty indicators, count badges, and close buttons.",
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
            category: "Navigation",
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
            category: "Navigation",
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
            slug: "command-palette",
            category: "Navigation",
            title: "CommandPalette",
            description: "Keyboard-first fuzzy command bar with highlighted match spans, section labels, and shortcut hints.",
            code: CODE_COMMAND_PALETTE,
            preview: rsx! {
                LiveFeatureComponent { name: "command-bar".to_string(), active_step: 0 }
            },
        }

        ShowcaseSection {
            slug: "notice",
            category: "Feedback",
            title: "Notice, EmptyState & ErrorState",
            description: "Inline status banners, structured empty states, and retryable error panels.",
            code: CODE_NOTICE,
            preview: rsx! {
                div { class: "space-y-4 rounded-2xl border border-border bg-surface/60 p-6",
                    Notice {
                        kind: notice_kind(),
                        message: match notice_kind() {
                            NoticeKind::Info => "Linux VM running · Docker ready on localhost:8080".to_string(),
                            NoticeKind::Warning => "Unstaged changes detected in 2 files before branch switch.".to_string(),
                            NoticeKind::Error => "Connection to remote relay timed out after 10s.".to_string(),
                        },
                    }
                    div { class: "flex items-center gap-1.5 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "kind" }
                        for (label, val) in [("info", NoticeKind::Info), ("warning", NoticeKind::Warning), ("error", NoticeKind::Error)] {
                            Button {
                                key: "{label}",
                                variant: if notice_kind() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| notice_kind.set(val),
                                "{label}"
                            }
                        }
                    }
                    div { class: "grid gap-4 sm:grid-cols-2",
                        div { class: "rounded-xl border border-border bg-card",
                            EmptyState {
                                title: "No matching notes".to_string(),
                                detail: "Create a Knowledge note or clear your search query.".to_string(),
                                icon: Some(LineIcon::Brain),
                            }
                        }
                        div { class: "rounded-xl border border-border bg-card",
                            ErrorState {
                                message: if retry_count() == 0 {
                                    "Could not reach local container socket.".to_string()
                                } else {
                                    format!("Retried local container socket ({}x).", retry_count())
                                },
                                on_retry: move |_| retry_count.set(retry_count() + 1),
                            }
                        }
                    }
                }
            },
        }
    }
}
