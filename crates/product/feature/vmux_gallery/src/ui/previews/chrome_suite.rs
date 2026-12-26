use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::a11y::{FocusTrap, RovingGroup, RovingOrientation};
use vmux_ui::components::action_menu::{ActionMenu, ActionMenuItem};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::empty_state::{EmptyState, SkeletonRows};
use vmux_ui::components::error_boundary::{ErrorBoundaryCard, PaneErrorBoundary};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::components::status_bar::{StatusBar, StatusBarItem, StatusDotTone};
use vmux_ui::components::tab_strip::{TabStrip, TabStripItem};
use vmux_ui::hooks::send;
use vmux_ui::icon::LineIcon;

#[component]
pub(crate) fn ChromeSuitePreview(state: GalleryUiState) -> Element {
    let disabled = state.disabled;
    rsx! {
        fieldset { disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::NoticeBanner => rsx! { NoticeBannerShowcase { state } },
                Story::ActionMenu => rsx! { ActionMenuShowcase { state } },
                Story::StatusBar => rsx! { StatusBarShowcase { state } },
                Story::TabStrip => rsx! { TabStripShowcase { state } },
                Story::EmptyState => rsx! { EmptyStateShowcase { state } },
                Story::PaneErrorBoundary => rsx! { PaneErrorBoundaryShowcase { state } },
                Story::FocusTrap => rsx! { FocusTrapShowcase { state } },
                _ => rsx! {},
            }
        }
    }
}

#[component]
fn NoticeBannerShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let tone = match state.choice.as_str() {
        "two" => NoticeTone::Warning,
        "three" => NoticeTone::Error,
        _ => NoticeTone::Info,
    };

    rsx! {
        div { class: "space-y-3",
            NoticeBanner {
                tone,
                compact: state.checked,
                title: "Background indexer paused".to_string(),
                detail: Some("Resume indexing to refresh workspace symbol search.".to_string()),
                action_label: Some("Resume".to_string()),
                on_action: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "NoticeBanner.action".into(),
                    });
                },
                on_dismiss: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "NoticeBanner.dismiss".into(),
                    });
                },
            }
            NoticeBanner {
                tone: NoticeTone::Success,
                compact: state.checked,
                title: "Vault encryption verified".to_string(),
                detail: Some("AES-256-GCM recovery key matches active profile.".to_string()),
            }
        }
    }
}

#[component]
fn ActionMenuShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let items = vec![
        ActionMenuItem {
            id: "stage".into(),
            label: "Stage file".into(),
            shortcut: Some("Space".into()),
            group: Some("Changes".into()),
            ..Default::default()
        },
        ActionMenuItem {
            id: "amend".into(),
            label: "Amend commit".into(),
            shortcut: Some("A".into()),
            group: Some("Changes".into()),
            ..Default::default()
        },
        ActionMenuItem {
            id: "discard".into(),
            label: "Discard changes".into(),
            shortcut: Some("X".into()),
            destructive: true,
            group: Some("Danger".into()),
            ..Default::default()
        },
        ActionMenuItem {
            id: "locked".into(),
            label: "Force push (protected)".into(),
            disabled: true,
            group: Some("Danger".into()),
            ..Default::default()
        },
    ];

    rsx! {
        div { class: "flex justify-start",
            ActionMenu {
                items,
                searchable: state.checked,
                aria_label: "Repository actions".to_string(),
                on_select: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("ActionMenu.select:{id}"),
                    });
                },
                on_dismiss: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "ActionMenu.dismiss".into(),
                    });
                },
            }
        }
    }
}

#[component]
fn StatusBarShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let dot_tone = if state.checked {
        StatusDotTone::Warning
    } else {
        StatusDotTone::Success
    };

    rsx! {
        div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/50",
            div { class: "flex h-24 items-center justify-center text-ui-xs text-muted-foreground",
                "Workspace pane viewport"
            }
            StatusBar {
                aria_label: "Workspace status".to_string(),
                leading: rsx! {
                    StatusBarItem {
                        label: "main".to_string(),
                        tone: Some(dot_tone),
                        icon: Some(LineIcon::GitBranch),
                        tooltip: Some("Current branch".to_string()),
                        on_click: move |_| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: "StatusBar.branch".into(),
                            });
                        },
                    }
                    StatusBarItem {
                        label: if state.checked { "2 pending".to_string() } else { "Clean".to_string() },
                        active: state.checked,
                    }
                },
                center: rsx! {
                    StatusBarItem {
                        label: "UTF-8 · LF".to_string(),
                    }
                },
                trailing: rsx! {
                    StatusBarItem {
                        label: "Rust".to_string(),
                        on_click: move |_| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: "StatusBar.language".into(),
                            });
                        },
                    }
                },
            }
        }
    }
}

#[component]
fn TabStripShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let active_id = match state.choice.as_str() {
        "two" => "list",
        "three" => "cycle",
        _ => "kanban",
    };
    let items = vec![
        TabStripItem {
            id: "kanban".into(),
            label: "Kanban".into(),
            pinned: true,
            active: active_id == "kanban",
            ..Default::default()
        },
        TabStripItem {
            id: "list".into(),
            label: "List".into(),
            dirty: state.checked,
            badge: Some("12".into()),
            closable: true,
            active: active_id == "list",
            ..Default::default()
        },
        TabStripItem {
            id: "cycle".into(),
            label: "Cycle".into(),
            closable: true,
            active: active_id == "cycle",
            ..Default::default()
        },
    ];

    rsx! {
        div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/50",
            TabStrip {
                items,
                active_id: Some(active_id.to_string()),
                aria_label: "Board views".to_string(),
                on_select: move |id: String| {
                    let choice = match id.as_str() {
                        "list" => "two",
                        "cycle" => "three",
                        _ => "one",
                    };
                    let _ = send(&GalleryChoiceRequest {
                        revision,
                        choice: choice.into(),
                    });
                },
                on_close: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("TabStrip.close:{id}"),
                    });
                },
                on_reorder: move |(from, to)| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("TabStrip.reorder:{from}->{to}"),
                    });
                },
            }
            div { class: "p-4 text-ui-xs text-muted-foreground", "Active view: {active_id}" }
        }
    }
}

#[component]
fn EmptyStateShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    rsx! {
        div { class: "space-y-4",
            div { class: "rounded-lg border border-border/60 bg-card/50",
                EmptyState {
                    icon: Some(LineIcon::Inbox),
                    title: "No tasks in this cycle".to_string(),
                    description: "Create a task or switch cycles to review planned work.".to_string(),
                    action_label: Some("New task".to_string()),
                    on_action: move |_| {
                        let _ = send(&GalleryClickRequest {
                            revision,
                            label: "EmptyState.action".into(),
                        });
                    },
                }
            }
            div { class: "rounded-lg border border-border/60 bg-card/50 p-4",
                SkeletonRows {
                    count: if state.checked { 4 } else { 3 },
                    row_height: 40,
                    show_avatar: state.checked,
                    show_trailing: true,
                }
            }
        }
    }
}

#[component]
fn PaneErrorBoundaryShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    rsx! {
        div { class: "space-y-4",
            PaneErrorBoundary {
                title: "Pane render boundary".to_string(),
                on_reset: move |_| {
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: false,
                    });
                },
                div { class: "rounded-lg border border-border/60 bg-card/50 p-4 text-ui-xs text-muted-foreground",
                    "Healthy child subtree protected by PaneErrorBoundary."
                }
            }
            ErrorBoundaryCard {
                title: "Inspector pane crashed".to_string(),
                summary: "invalid snapshot payload at offset 42".to_string(),
                on_copy: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "ErrorBoundaryCard.copy".into(),
                    });
                },
                on_reset: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "ErrorBoundaryCard.reset".into(),
                    });
                },
            }
        }
    }
}

#[component]
fn FocusTrapShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let active_id = match state.choice.as_str() {
        "two" => "two",
        "three" => "three",
        _ => "one",
    };

    rsx! {
        FocusTrap {
            active: state.checked,
            role: Some("region".to_string()),
            aria_label: Some("Trapped controls".to_string()),
            class: "rounded-lg border border-border/60 bg-card/50 p-4 space-y-3".to_string(),
            on_escape: move |_| {
                let _ = send(&GalleryCheckedRequest {
                    revision,
                    checked: false,
                });
            },
            p { class: "text-ui-xs text-muted-foreground",
                "Use arrow keys across RovingGroup items; toggle checked to activate FocusTrap."
            }
            RovingGroup {
                item_ids: vec!["one".into(), "two".into(), "three".into()],
                active_id: active_id.to_string(),
                orientation: RovingOrientation::Horizontal,
                role: Some("toolbar".to_string()),
                aria_label: Some("Roving toolbar".to_string()),
                class: "flex items-center gap-2".to_string(),
                on_active_change: move |choice| {
                    let _ = send(&GalleryChoiceRequest { revision, choice });
                },
                for (id, label) in [("one", "First"), ("two", "Second"), ("three", "Third")] {
                    Button {
                        key: "{id}",
                        size: ButtonSize::Sm,
                        variant: if active_id == id { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        onclick: move |_| {
                            let _ = send(&GalleryChoiceRequest {
                                revision,
                                choice: id.into(),
                            });
                        },
                        "{label}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn chrome_suite_preview_renders_all_seven_primitives() {
        for (story, expected_marker) in [
            (Story::NoticeBanner, "data-vmux-notice-banner"),
            (Story::ActionMenu, "data-vmux-action-menu"),
            (Story::StatusBar, "data-vmux-status-bar"),
            (Story::TabStrip, "data-vmux-tab-strip"),
            (Story::EmptyState, "data-vmux-skeleton-rows"),
            (Story::PaneErrorBoundary, "data-vmux-error-boundary-card"),
            (Story::FocusTrap, "data-vmux-roving-group"),
        ] {
            let state = GalleryUiState {
                story,
                checked: true,
                ..Default::default()
            };
            let mut dom =
                VirtualDom::new_with_props(ChromeSuitePreview, ChromeSuitePreviewProps { state });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(expected_marker),
                "expected {expected_marker} for {story:?}, got: {html}"
            );
        }
    }
}
