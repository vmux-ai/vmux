use dioxus::prelude::*;
use vmux_ui::components::accordion::{Accordion, AccordionSection};
use vmux_ui::components::alert_dialog::{
    AlertDialogAction, AlertDialogActions, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogRoot, AlertDialogTitle,
};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};
use vmux_ui::components::dropdown::{ActionMenu, MenuItem, MenuSeparator};
use vmux_ui::components::error_state::{EmptyState, ErrorState};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::popover::{Popover, PopoverPlacement};
use vmux_ui::components::toast::{ToastItem, ToastStack, ToastTone};
use vmux_ui::components::tooltip::{Tooltip, TooltipPlacement};
use vmux_ui::icon::LineIcon;

use super::ShowcaseSection;

const CODE_ACCORDION: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::accordion::{Accordion, AccordionSection};

#[component]
fn ArchitectureFaq() -> Element {
    let mut expanded = use_signal(|| vec!["ecs".to_string()]);
    let items = vec![
        AccordionSection::new("ecs", "Pure-data ECS", "State and transitions live in Bevy systems."),
        AccordionSection::new("ui", "Thin UI projection", "Dioxus reads UiState and emits UiEvent."),
    ];
    rsx! {
        Accordion {
            items,
            expanded_ids: expanded(),
            on_toggle: move |id: String| {
                expanded.with_mut(|list| {
                    if let Some(pos) = list.iter().position(|item| item == &id) {
                        list.remove(pos);
                    } else {
                        list.push(id);
                    }
                });
            },
        }
    }
}"#;

const CODE_POPOVER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::popover::{Popover, PopoverPlacement};

#[component]
fn InfoPopover() -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        Popover {
            open: open(),
            placement: PopoverPlacement::Bottom,
            on_open_change: move |next| open.set(next),
            trigger: rsx! { Button { variant: ButtonVariant::Outline, "Open Popover" } },
            "Anchored popover content"
        }
    }
}"#;

const CODE_TOOLTIP: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::tooltip::{Tooltip, TooltipPlacement};

#[component]
fn SplitHint() -> Element {
    rsx! {
        Tooltip {
            label: "Split pane right (⌘D)".into(),
            placement: TooltipPlacement::Top,
            Button { variant: ButtonVariant::Outline, "Hover or focus me" }
        }
    }
}"#;

const CODE_DIALOG: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::dialog::{DialogContent, DialogDescription, DialogRoot, DialogTitle};

#[component]
fn WorkspaceDialog() -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        DialogRoot {
            open: Some(open()),
            on_open_change: Callback::new(move |next| open.set(next)),
            DialogContent {
                DialogTitle { "Create Workspace" }
                DialogDescription { "Configure repository branch and isolated worktree." }
            }
        }
    }
}"#;

const CODE_ALERT_DIALOG: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::alert_dialog::{
    AlertDialogAction, AlertDialogActions, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogRoot, AlertDialogTitle,
};

#[component]
fn DeleteWorktreeAlert() -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        AlertDialogRoot {
            open: Some(open()),
            on_open_change: Callback::new(move |next| open.set(next)),
            AlertDialogContent {
                AlertDialogTitle { "Delete worktree?" }
                AlertDialogDescription { "Uncommitted changes will be removed." }
                AlertDialogActions {
                    AlertDialogCancel { "Cancel" }
                    AlertDialogAction { "Delete" }
                }
            }
        }
    }
}"#;

const CODE_ACTION_MENU: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::dropdown::{ActionMenu, MenuItem, MenuSeparator};

#[component]
fn ItemActions() -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        ActionMenu {
            open: open(),
            label: "Actions".into(),
            on_open_change: move |next| open.set(next),
            MenuItem { label: "Rename".into(), shortcut: Some("F2".into()), onclick: move |_| open.set(false) }
            MenuSeparator {}
            MenuItem { label: "Delete".into(), destructive: true, onclick: move |_| open.set(false) }
        }
    }
}"#;

const CODE_TOAST: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::toast::{ToastItem, ToastStack, ToastTone};

#[component]
fn BuildToasts() -> Element {
    let mut toasts = use_signal(|| vec![
        ToastItem {
            id: "t-1".into(),
            title: "Build succeeded".into(),
            detail: Some("vmux_ui compiled in 1.4s".into()),
            tone: ToastTone::Success,
            action_label: None,
        },
    ]);
    rsx! {
        ToastStack {
            items: toasts(),
            on_dismiss: move |id: String| toasts.with_mut(|list| list.retain(|t| t.id != id)),
        }
    }
}"#;

const CODE_NOTICE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::notice::{Notice, NoticeKind};

#[component]
fn VmStatusNotice() -> Element {
    rsx! {
        Notice { kind: NoticeKind::Info, message: "Linux VM ready on localhost:8080".into() }
    }
}"#;

const CODE_EMPTY_STATE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::error_state::EmptyState;
use vmux_ui::icon::LineIcon;

#[component]
fn EmptyNotes() -> Element {
    rsx! {
        EmptyState {
            title: "No matching notes".into(),
            detail: "Try a broader filter.".into(),
            icon: Some(LineIcon::Brain),
        }
    }
}"#;

const CODE_ERROR_STATE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::error_state::ErrorState;

#[component]
fn DaemonError() -> Element {
    let mut attempts = use_signal(|| 0u32);
    rsx! {
        ErrorState {
            message: "Could not reach local daemon.".into(),
            on_retry: move |_| attempts += 1,
        }
    }
}"#;

#[component]
pub(super) fn OverlaysFeedbackSections() -> Element {
    let mut acc_expanded = use_signal(|| vec!["ecs".to_string()]);
    let mut acc_multiple = use_signal(|| false);
    let mut popover_open = use_signal(|| false);
    let mut popover_place = use_signal(|| PopoverPlacement::Bottom);
    let mut dialog_open = use_signal(|| false);
    let mut alert_open = use_signal(|| false);
    let mut alert_status = use_signal(|| "idle".to_string());
    let mut menu_open = use_signal(|| false);
    let mut menu_last = use_signal(|| "none".to_string());
    let mut toasts = use_signal(|| {
        vec![ToastItem {
            id: "t-1".into(),
            title: "Build succeeded".into(),
            detail: Some("vmux_ui compiled in 1.4s".into()),
            tone: ToastTone::Success,
            action_label: Some("Logs".into()),
        }]
    });
    let mut toast_seq = use_signal(|| 1usize);
    let mut toast_action = use_signal(|| "none".to_string());
    let mut notice_kind = use_signal(|| NoticeKind::Info);
    let mut retry_count = use_signal(|| 0usize);

    rsx! {
        ShowcaseSection {
            slug: "accordion",
            category: "Overlays & Disclosure",
            title: "Accordion",
            description: "Smooth grid-rows collapsible disclosure sections with Single or Multiple expansion and Arrow/Home/End navigation.",
            code: CODE_ACCORDION,
            preview: rsx! {
                div { class: "space-y-4 rounded-2xl border border-border bg-surface/60 p-6",
                    Accordion {
                        id_prefix: "demo-acc".to_string(),
                        expanded_ids: acc_expanded(),
                        on_toggle: move |id: String| {
                            let mut next = acc_expanded();
                            if let Some(pos) = next.iter().position(|item| item == &id) {
                                next.remove(pos);
                            } else {
                                if !acc_multiple() {
                                    next.clear();
                                }
                                next.push(id);
                            }
                            acc_expanded.set(next);
                        },
                        items: vec![
                            AccordionSection {
                                id: "ecs".into(),
                                title: "Shared ECS primitive logic".into(),
                                subtitle: Some("Single source of truth across Desktop, TUI, and Web".into()),
                                disabled: false,
                                content: rsx! {
                                    crate::mdx::render::InlineText {
                                        text: "Headless state and transitions live in `vmux_ecs` (`AccordionPlugin`, `RadioGroupPlugin`, `SliderPlugin`, `PopoverPlugin`, `RovingFocusPlugin`).".to_string()
                                    }
                                },
                            },
                            AccordionSection {
                                id: "tokens".into(),
                                title: "12-step OKLCH neutral scale".into(),
                                subtitle: Some("Parametric hue & chroma per preset".into()),
                                disabled: false,
                                content: rsx! { "All surfaces, borders, and semantic status accents automatically pass WCAG 2.1 AA in Light and Dark." },
                            },
                            AccordionSection {
                                id: "disabled".into(),
                                title: "Disabled section".into(),
                                subtitle: None,
                                disabled: true,
                                content: rsx! { "Unavailable." },
                            },
                        ],
                    }
                    div { class: "flex items-center gap-2 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "mode" }
                        Button {
                            variant: if !acc_multiple() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                acc_multiple.set(false);
                                let mut expanded = acc_expanded();
                                if expanded.len() > 1 {
                                    expanded.truncate(1);
                                    acc_expanded.set(expanded);
                                }
                            },
                            "single"
                        }
                        Button {
                            variant: if acc_multiple() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| acc_multiple.set(true),
                            "multiple"
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "popover",
            category: "Overlays & Disclosure",
            title: "Popover",
            description: "Anchored floating dialog surface with 4 placements, Escape/outside-click dismissal, and entrance animation.",
            code: CODE_POPOVER,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60",
                    div { class: "flex min-h-36 items-center justify-center px-6 py-8",
                        Popover {
                            open: popover_open(),
                            placement: popover_place(),
                            aria_label: "Quick filters".to_string(),
                            on_open_change: move |next| popover_open.set(next),
                            trigger: rsx! { Button { variant: ButtonVariant::Outline, "Toggle Popover" } },
                            div { class: "space-y-2",
                                p { class: "text-xs font-semibold text-foreground", "Display Options" }
                                p { class: "text-xs text-muted-foreground", "Press Escape or click outside to dismiss." }
                                div { class: "flex justify-end pt-1",
                                    Button { size: ButtonSize::Xs, variant: ButtonVariant::Primary, onclick: move |_| popover_open.set(false), "Done" }
                                }
                            }
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                        span { class: "font-mono text-[11px] text-text-faint", "placement" }
                        for (label, val) in [("top", PopoverPlacement::Top), ("bottom", PopoverPlacement::Bottom), ("left", PopoverPlacement::Left), ("right", PopoverPlacement::Right)] {
                            Button {
                                key: "pop-{label}",
                                variant: if popover_place() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| popover_place.set(val),
                                "{label}"
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "tooltip",
            category: "Overlays & Disclosure",
            title: "Tooltip",
            description: "Delayed pointer-and-focus tooltips supporting Top, Bottom, Left, and Right placement.",
            code: CODE_TOOLTIP,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-center gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-10",
                    Tooltip { label: "Top hint".to_string(), placement: TooltipPlacement::Top,
                        Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Top" }
                    }
                    Tooltip { label: "Bottom hint".to_string(), placement: TooltipPlacement::Bottom,
                        Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Bottom" }
                    }
                    Tooltip { label: "Left hint".to_string(), placement: TooltipPlacement::Left,
                        Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Left" }
                    }
                    Tooltip { label: "Right hint".to_string(), placement: TooltipPlacement::Right,
                        Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Right" }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "dialog",
            category: "Overlays & Disclosure",
            title: "Dialog",
            description: "Modal dialog with frosted scrim, focus restoration, Escape dismissal, and automatic ARIA title/description wiring.",
            code: CODE_DIALOG,
            preview: rsx! {
                div { class: "flex items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    Button { variant: ButtonVariant::Primary, onclick: move |_| dialog_open.set(true), "Open Dialog" }
                    span { class: "font-mono text-xs text-text-faint", if dialog_open() { "state: open" } else { "state: closed" } }
                    DialogRoot {
                        open: Some(dialog_open()),
                        on_open_change: Callback::new(move |next| dialog_open.set(next)),
                        DialogContent {
                            DialogTitle { "Create Isolated Worktree" }
                            DialogDescription { "Spawns a clean git worktree under ~/.vmux/worktrees with zero cross-branch lock contention." }
                            div { class: "flex justify-end gap-2 pt-2",
                                Button { variant: ButtonVariant::Ghost, size: ButtonSize::Sm, onclick: move |_| dialog_open.set(false), "Cancel" }
                                Button { variant: ButtonVariant::Primary, size: ButtonSize::Sm, onclick: move |_| dialog_open.set(false), "Create" }
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "alert-dialog",
            category: "Overlays & Disclosure",
            title: "AlertDialog",
            description: "High-stakes destructive confirmation modal using `role=\"alertdialog\"` without accidental backdrop dismiss.",
            code: CODE_ALERT_DIALOG,
            preview: rsx! {
                div { class: "flex items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    Button { variant: ButtonVariant::Destructive, onclick: move |_| alert_open.set(true), "Delete Worktree" }
                    span { class: "font-mono text-xs text-text-faint", "last action: {alert_status()}" }
                    AlertDialogRoot {
                        open: Some(alert_open()),
                        on_open_change: Callback::new(move |next| alert_open.set(next)),
                        AlertDialogContent {
                            AlertDialogTitle { "Remove worktree permanently?" }
                            AlertDialogDescription { "Any untracked scratch files in this branch checkout will be deleted." }
                            AlertDialogActions {
                                AlertDialogCancel { on_click: move |_| alert_status.set("cancelled".to_string()), "Cancel" }
                                AlertDialogAction { on_click: move |_| alert_status.set("deleted".to_string()), "Delete" }
                            }
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "action-menu",
            category: "Overlays & Disclosure",
            title: "ActionMenu & Dropdown",
            description: "Anchored menu trigger with keyboard navigation, shortcut hints, separators, and destructive items.",
            code: CODE_ACTION_MENU,
            preview: rsx! {
                div { class: "flex min-h-36 items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    ActionMenu {
                        open: menu_open(),
                        label: "Row actions".to_string(),
                        on_open_change: move |next| menu_open.set(next),
                        MenuItem { label: "Rename".to_string(), icon: Some(LineIcon::Pencil), shortcut: Some("F2".to_string()), onclick: move |_| { menu_last.set("rename".to_string()); menu_open.set(false); } }
                        MenuItem { label: "Duplicate".to_string(), icon: Some(LineIcon::Copy), shortcut: Some("⌘D".to_string()), onclick: move |_| { menu_last.set("duplicate".to_string()); menu_open.set(false); } }
                        MenuSeparator {}
                        MenuItem { label: "Delete".to_string(), icon: Some(LineIcon::Trash), destructive: true, onclick: move |_| { menu_last.set("delete".to_string()); menu_open.set(false); } }
                    }
                    span { class: "font-mono text-xs text-text-faint", "last: {menu_last()}" }
                }
            },
        }

        ShowcaseSection {
            slug: "toast",
            category: "Feedback",
            title: "ToastStack",
            description: "Live-region toast notification stack backed by `vmux_ecs::ToastPlugin` with semantic tone dots and action buttons.",
            code: CODE_TOAST,
            preview: rsx! {
                div { class: "space-y-4 rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "flex flex-wrap items-center gap-2",
                        for (label, tone, title) in [
                            ("Info", ToastTone::Info, "Relay connected"),
                            ("Success", ToastTone::Success, "Checks passed"),
                            ("Warning", ToastTone::Warning, "Stale lock cleared"),
                            ("Error", ToastTone::Error, "Push rejected"),
                        ] {
                            Button {
                                key: "push-{label}",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    let seq = toast_seq() + 1;
                                    toast_seq.set(seq);
                                    let mut next = toasts();
                                    next.push(ToastItem {
                                        id: format!("t-{seq}"),
                                        title: title.to_string(),
                                        detail: Some(format!("Event #{seq}")),
                                        tone,
                                        action_label: None,
                                    });
                                    toasts.set(next);
                                },
                                "+ {label}"
                            }
                        }
                    }
                    ToastStack {
                        items: toasts(),
                        on_action: move |id: String| {
                            toast_action.set(id);
                        },
                        on_dismiss: move |id: String| {
                            let mut next = toasts();
                            next.retain(|item| item.id != id);
                            toasts.set(next);
                        },
                    }
                    span { class: "block font-mono text-[11px] text-text-faint", "last action: {toast_action}" }
                }
            },
        }

        ShowcaseSection {
            slug: "notice",
            category: "Feedback",
            title: "Notice",
            description: "Inline status banners for Info, Warning, and Error messages.",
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
                }
            },
        }

        ShowcaseSection {
            slug: "empty-state",
            category: "Feedback",
            title: "EmptyState",
            description: "Calm structured zero-data placeholder with optional icon and primary call to action.",
            code: CODE_EMPTY_STATE,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "rounded-xl border border-border bg-card",
                        EmptyState {
                            title: "No matching notes".to_string(),
                            detail: "Create a Knowledge note or clear your search query.".to_string(),
                            icon: Some(LineIcon::Brain),
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "error-state",
            category: "Feedback",
            title: "ErrorState",
            description: "Recoverable failure state with localized title and retry handler.",
            code: CODE_ERROR_STATE,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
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
            },
        }
    }
}
