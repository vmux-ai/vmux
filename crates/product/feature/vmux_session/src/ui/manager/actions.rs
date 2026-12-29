use dioxus::prelude::*;
use vmux_session::SessionSummary;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::dropdown::{ActionMenu, DropdownAlign, MenuItem};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{BuiltinIconView, GitIconView, LineIcon, LineIconView};
use vmux_ui::navigation::{NavigationGesture, PageNavigation};
use vmux_ui::primitives::Attributes;

use crate::event::SessionsCleanup;

use super::super::manager_controller::*;
use super::super::manager_model::*;

#[component]
pub(super) fn SessionActions(resume: ResumeTarget, editor_url: String, git_url: String) -> Element {
    rsx! {
        div { class: "flex shrink-0 justify-end gap-0.5",
            SessionActionButton {
                label: translate("sessions-open-chat"),
                visibility: "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100".to_string(),
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    PageNavigation::gesture(
                        String::from(&resume),
                        NavigationGesture::from_mouse(&event),
                    );
                },
                LineIconView { icon: LineIcon::MessagesRound, class: "size-3.5".to_string() }
            }
            if !editor_url.is_empty() {
                SessionActionButton {
                    label: translate("editor-editor"),
                    visibility: "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100".to_string(),
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        PageNavigation::click(editor_url.clone(), &event);
                    },
                    BuiltinIconView {
                        icon: vmux_api::BuiltinIcon::Code,
                        class: "size-3.5".to_string(),
                    }
                }
            }
            if !git_url.is_empty() {
                SessionActionButton {
                    label: translate("git-title"),
                    visibility: "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100".to_string(),
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        PageNavigation::click(git_url.clone(), &event);
                    },
                    GitIconView { class: "size-3.5".to_string() }
                }
            }
        }
    }
}

#[component]
pub(super) fn SessionRowMenu(session: SessionSummary, title: String, children: Element) -> Element {
    let mut confirm_open = use_signal(|| false);
    let archive = ArchiveTarget::from(&session);
    let cleanup = DeleteTarget::from(&session);
    let cleanup_title = title;
    let archived = session.archived_at > 0;
    let mutations = use_context::<SessionMutations>();
    rsx! {
        ContextMenu {
            ContextMenuTrigger { {children} }
            ContextMenuContent {
                if !archived {
                    ContextMenuItem {
                        on_select: move |_: String| mutations.archive(vec![archive.clone()]),
                        LineIconView { icon: LineIcon::Archive, class: "mr-2 size-3.5" }
                        {translate("common-archive")}
                    }
                }
                ContextMenuItem {
                    on_select: move |_: String| confirm_open.set(true),
                    LineIconView { icon: LineIcon::Trash, class: "mr-2 size-3.5" }
                    {translate("sessions-delete")}
                }
            }
        }
        ConfirmDialog {
            open: confirm_open(),
            title: translate("sessions-delete"),
            description: translate_with(
                "sessions-delete-detail",
                &[("name", TranslationValue::String(&cleanup_title))],
            ),
            confirm_label: translate("sessions-delete"),
            on_confirm: move |_| {
                confirm_open.set(false);
                let _ = send(&SessionsCleanup {
                    ids: vec![cleanup.id.clone()],
                });
            },
            on_cancel: move |_| confirm_open.set(false),
        }
    }
}

#[component]
fn SessionActionButton(
    label: String,
    visibility: String,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex size-7 items-center justify-center rounded-md text-muted-foreground transition-all hover:bg-foreground/[0.08] hover:text-foreground {visibility}",
            title: label.clone(),
            aria_label: label,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

#[component]
pub(super) fn SessionArchiveAllMenu(
    targets: Vec<ArchiveTarget>,
    restorable: Vec<ArchiveTarget>,
    collapsed: bool,
    on_toggle: EventHandler<()>,
) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        ActionMenu {
            open: open(),
            label: translate("sessions-actions"),
            align: DropdownAlign::End,
            class: "shrink-0".to_string(),
            popup_class: "w-40 p-1".to_string(),
            on_open_change: move |next| open.set(next),
            SessionGroupMenuItems {
                targets, restorable, collapsed, on_toggle,
                on_close: move |_| open.set(false),
            }
        }
    }
}

#[component]
pub(super) fn SessionGroupMenuItems(
    targets: Vec<ArchiveTarget>,
    restorable: Vec<ArchiveTarget>,
    collapsed: bool,
    on_toggle: EventHandler<()>,
    #[props(default)] context: bool,
    #[props(default)] on_close: Option<EventHandler<()>>,
) -> Element {
    let mutations = use_context::<SessionMutations>();
    rsx! {
        if !targets.is_empty() {
            SessionGroupMenuItem { context, icon: LineIcon::Archive,
                label: translate("sessions-archive-all"),
                on_select: move |_| { if let Some(close) = on_close { close.call(()); } mutations.archive(targets.clone()); },
            }
        }
        if !restorable.is_empty() {
            SessionGroupMenuItem { context, icon: LineIcon::RotateCcw,
                label: translate("common-restore"),
                on_select: move |_| { if let Some(close) = on_close { close.call(()); } mutations.restore(restorable.clone()); },
            }
        }
        SessionGroupMenuItem { context,
            icon: LineIcon::ChevronDown,
            label: translate(if collapsed { "common-expand" } else { "common-collapse" }),
            on_select: move |_| { if let Some(close) = on_close { close.call(()); } on_toggle.call(()); },
        }
    }
}

#[component]
fn SessionGroupMenuItem(
    context: bool,
    icon: LineIcon,
    label: String,
    on_select: EventHandler<()>,
) -> Element {
    if context {
        return rsx! { ContextMenuItem {
            attributes: Vec::from(Attributes::new().attr("aria-label", label.clone())),
            on_select: move |_: String| on_select.call(()),
            LineIconView { icon, class: "mr-2 size-3.5" }
            "{label}"
        } };
    }
    rsx! { MenuItem {
        icon: Some(icon),
        label,
        onclick: move |_| on_select.call(()),
    } }
}

#[component]
pub(super) fn SessionContextView(context: SessionContext, loading: bool) -> Element {
    let project_seed = if context.project_identity.is_empty() {
        context.project.clone()
    } else {
        context.project_identity.clone()
    };
    rsx! {
        div { class: "flex min-w-0 flex-1 items-center gap-1.5",
            if loading {
                Skeleton { class: "h-[18px] w-16 rounded-md bg-foreground/[0.055]" }
                Skeleton { class: "h-[18px] w-12 rounded-md bg-foreground/[0.045]" }
            } else if !context.project.is_empty() {
                MetadataPill {
                    label: context.project.clone(),
                    url: context.project_url.clone(),
                    leading: rsx! {
                        IdentityOrb {
                            seed: project_seed,
                            alt: context.project,
                            class: "size-2.5".to_string(),
                        }
                    },
                }
            }
            if !loading && !context.branch.is_empty() {
                MetadataPill { label: context.branch, url: context.git_url, icon: Some(LineIcon::GitBranch), mono: true }
            }
        }
    }
}

#[component]
pub(super) fn MetadataPill(
    label: String,
    #[props(default)] url: String,
    #[props(default)] title: String,
    #[props(default)] dot: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default = rsx! {})] leading: Element,
    #[props(default)] mono: bool,
) -> Element {
    let label_class = if mono { "font-mono" } else { "" };
    let linked = !url.is_empty();
    let link_class = if linked {
        "cursor-pointer transition-colors hover:bg-foreground/[0.075] hover:text-foreground"
    } else {
        ""
    };
    let title = if title.is_empty() {
        label.clone()
    } else {
        title
    };
    rsx! {
        a { class: "inline-flex h-[18px] max-w-full min-w-0 items-center gap-1 rounded-md bg-foreground/[0.045] px-1.5 text-[10px] text-muted-foreground {link_class}", title,
            href: linked.then_some(url.clone()),
            onclick: move |event: MouseEvent| {
                if linked {
                    event.prevent_default();
                    event.stop_propagation();
                    PageNavigation::click(url.clone(), &event);
                }
            },
            if !dot.is_empty() {
                span { class: "size-1.5 shrink-0 rounded-full {dot}" }
            }
            if let Some(icon) = icon {
                LineIconView { icon, class: "size-2.5 shrink-0 opacity-65".to_string() }
            }
            {leading}
            span { class: "max-w-32 truncate {label_class}", "{label}" }
        }
    }
}

#[component]
pub(super) fn SessionIdPill(label: String, title: String) -> Element {
    rsx! {
        span {
            class: "hidden h-[18px] w-[6.75rem] shrink-0 items-center justify-center rounded-md bg-foreground/[0.025] px-1.5 font-mono text-[9px] text-muted-foreground/55 md:inline-flex",
            title,
            "{label}"
        }
    }
}
