use dioxus::prelude::*;
use vmux_session::SessionSummary;
use vmux_ui::components::alert_dialog::{
    AlertDialogAction, AlertDialogActions, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogRoot, AlertDialogTitle,
};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::context_menu::{
    ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger,
};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownPopup};
use vmux_ui::components::sheet::SheetHeaderAction;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{BuiltinIconView, GitIconView, LineIcon, LineIconView};
use vmux_ui::navigation::PageNavigation;
use vmux_ui::primitives::Attributes;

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
                    resume.click(&event);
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
    let archive = ArchiveTarget::from_session(&session);
    let cleanup = DeleteTarget::from_session(&session);
    let cleanup_title = title;
    let archived = session.archived_at > 0;
    let mutations = use_context::<SessionMutations>();
    let confirm = use_memo(move || Some(confirm_open()));
    let value = use_signal(String::new);
    rsx! {
        ContextMenu {
            attributes: vec![],
            ContextMenuTrigger { attributes: vec![], {children} }
            ContextMenuContent { attributes: vec![],
                if !archived {
                    ContextMenuItem {
                        index: 0usize,
                        value: Into::<ReadSignal<String>>::into(value),
                        on_select: move |_: String| mutations.archive(vec![archive.clone()]),
                        attributes: vec![],
                        LineIconView { icon: LineIcon::Archive, class: "mr-2 size-3.5" }
                        {translate("common-archive")}
                    }
                }
                ContextMenuItem {
                    index: usize::from(!archived),
                    value: Into::<ReadSignal<String>>::into(value),
                    on_select: move |_: String| confirm_open.set(true),
                    attributes: vec![],
                    LineIconView { icon: LineIcon::Trash, class: "mr-2 size-3.5" }
                    {translate("sessions-delete")}
                }
            }
        }
        AlertDialogRoot {
            open: Into::<ReadSignal<Option<bool>>>::into(confirm),
            on_open_change: Callback::new(move |next| confirm_open.set(next)),
            default_open: false,
            attributes: vec![],
            AlertDialogContent { attributes: vec![],
                AlertDialogTitle { attributes: vec![], {translate("sessions-delete")} }
                AlertDialogDescription { attributes: vec![],
                    {translate_with(
                        "sessions-delete-detail",
                        &[("name", TranslationValue::String(&cleanup_title))],
                    )}
                }
                AlertDialogActions { attributes: vec![],
                    AlertDialogCancel {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            confirm_open.set(false);
                        })),
                        {translate("common-cancel")}
                    }
                    AlertDialogAction {
                        attributes: vec![],
                        on_click: Some(EventHandler::new(move |event: MouseEvent| {
                            event.stop_propagation();
                            confirm_open.set(false);
                            mutations.cleanup(cleanup.clone());
                        })),
                        {translate("sessions-delete")}
                    }
                }
            }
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
    let label = translate("sessions-actions");
    rsx! {
        Dropdown {
            open: open(),
            class: "shrink-0".to_string(),
            on_dismiss: move |_| open.set(false),
            SheetHeaderAction {
                label,
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    open.set(!open());
                },
                LineIconView { icon: LineIcon::Ellipsis, class: "size-3.5 shrink-0".to_string() }
            }
            if open() {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-40 p-1",
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    SessionGroupMenuItems {
                        targets, restorable, collapsed, on_toggle,
                        on_close: move |_| open.set(false),
                    }
                }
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
    let restore_index = usize::from(!targets.is_empty());
    let toggle_index = restore_index + usize::from(!restorable.is_empty());
    rsx! {
        if !targets.is_empty() {
            SessionGroupMenuItem { context, index: 0usize, icon: LineIcon::Archive,
                label: translate("sessions-archive-all"),
                on_select: move |_| { if let Some(close) = on_close { close.call(()); } mutations.archive(targets.clone()); },
            }
        }
        if !restorable.is_empty() {
            SessionGroupMenuItem { context, index: restore_index, icon: LineIcon::RotateCcw,
                label: translate("common-restore"),
                on_select: move |_| { if let Some(close) = on_close { close.call(()); } mutations.restore(restorable.clone()); },
            }
        }
        SessionGroupMenuItem { context, index: toggle_index,
            icon: LineIcon::ChevronDown,
            label: translate(if collapsed { "common-expand" } else { "common-collapse" }),
            on_select: move |_| { if let Some(close) = on_close { close.call(()); } on_toggle.call(()); },
        }
    }
}

#[component]
fn SessionGroupMenuItem(
    context: bool,
    index: usize,
    icon: LineIcon,
    label: String,
    on_select: EventHandler<()>,
) -> Element {
    let value = use_signal(String::new);
    if context {
        return rsx! { ContextMenuItem {
            index, value: Into::<ReadSignal<String>>::into(value), attributes: Attributes::new().attr("aria-label", label.clone()).into_vec(),
            on_select: move |_: String| on_select.call(()),
            LineIconView { icon, class: "mr-2 size-3.5" }
            "{label}"
        } };
    }
    rsx! { button {
        r#type: "button", role: "menuitem",
        class: "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[11px] text-foreground/75 transition-colors hover:bg-foreground/[0.08] hover:text-foreground",
        onclick: move |_| on_select.call(()),
        LineIconView { icon, class: "size-3.5 shrink-0" }
        span { "{label}" }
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
