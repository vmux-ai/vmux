use std::collections::HashMap;

use dioxus::prelude::*;
use vmux_session::{SessionSummary, StageSummary};
use vmux_ui::components::avatar::{AgentThumbnail, IdentityOrb};
use vmux_ui::components::checkbox::{Checkbox, CheckboxTone};
use vmux_ui::components::context_menu::{ContextMenu, ContextMenuContent, ContextMenuTrigger};
use vmux_ui::components::manager::ManagerView;
use vmux_ui::components::motion::{Collapse, Collapsible};
use vmux_ui::components::sheet::SheetHeaderChevron;
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::primitives::Attributes;

use super::super::manager_controller::*;
use super::super::manager_model::*;
use super::actions::{
    MetadataPill, SessionActions, SessionArchiveAllMenu, SessionContextView, SessionGroupMenuItems,
    SessionIdPill, SessionRowMenu,
};
use crate::event::{SessionRepositories, SessionRepository};
use crate::state::ManagerUiState;

#[component]
fn SessionsList(
    groups: Vec<StageGroup>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    preview: Option<usize>,
    scrollable: bool,
) -> Element {
    rsx! {
        div { class: if scrollable { "min-h-0 flex-1 overflow-auto" } else { "contents" },
            div { class: "w-full min-w-0 space-y-2 p-2",
                for group in groups {
                    if !group.sessions.is_empty() {
                        SessionGroup {
                            key: "{group.stage.id}",
                            view: ManagerView::List,
                            stage: group.stage,
                            sessions: group.sessions,
                            repositories: repositories.clone(),
                            selection,
                            preview,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SessionsBoard(
    groups: Vec<StageGroup>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    preview: Option<usize>,
    scrollable: bool,
) -> Element {
    rsx! {
        div { class: if scrollable { "min-h-0 flex-1 overflow-auto px-2 pb-2" } else { "shrink-0 px-2 pb-2" },
            div { class: "flex min-h-full w-max items-start gap-2",
                for group in groups {
                    if !group.sessions.is_empty() {
                        SessionGroup {
                            key: "{group.stage.id}",
                            view: ManagerView::Grid,
                            stage: group.stage,
                            sessions: group.sessions,
                            repositories: repositories.clone(),
                            selection,
                            preview,
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn SessionGroups(
    groups: Vec<StageGroup>,
    repositories: SessionRepositories,
    view: ManagerView,
    #[props(default)] preview: Option<usize>,
    #[props(default = true)] scrollable: bool,
) -> Element {
    let selection = try_consume_context::<SessionSelection>();
    if view == ManagerView::List {
        return rsx! { SessionsList { groups, repositories, selection, preview, scrollable } };
    }
    rsx! { SessionsBoard { groups, repositories, selection, preview, scrollable } }
}

#[component]
pub(super) fn SessionGroup(
    view: ManagerView,
    stage: StageSummary,
    sessions: Vec<SessionSummary>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    preview: Option<usize>,
) -> Element {
    let initially_collapsed = preview.is_some() && stage.id == "stale";
    let mut collapsed = use_signal(move || initially_collapsed);
    let pager = SessionPager::use_state(preview);
    let total = sessions.len();
    let visible = pager.visible(total);
    let group = use_memo(use_reactive((&stage, &sessions), |(stage, sessions)| {
        StageGroupPresentation::new(&stage, &sessions)
    }));
    let group = group.read();
    let section_class = if view == ManagerView::List {
        "p-1"
    } else {
        "w-[min(20rem,calc(100vw-2rem))] shrink-0 px-1 pb-1"
    };
    rsx! {
        section { class: "group/session-section {section_class}",
            ContextMenu {
                attributes: Vec::from(Attributes::new().class("contents")),
                ContextMenuTrigger {
                    attributes: Vec::from(
                        Attributes::new()
                            .class("contents")
                            .attr("aria-label", translate_humanized(&stage.name)),
                    ),
            header { class: "sticky top-0 z-10 flex h-8 w-full items-center gap-2 bg-background px-1 text-left",
                div { class: "flex h-7 w-fit max-w-full min-w-0 items-center gap-1 px-1",
                    SheetHeaderChevron {
                        expanded: !collapsed(),
                        label: if collapsed() { translate("common-expand") } else { translate("common-collapse") },
                        onclick: move |event: MouseEvent| {
                            event.stop_propagation();
                            collapsed.set(!collapsed());
                        },
                    }
                    button {
                        r#type: "button",
                        class: "flex min-w-0 items-center gap-2 pr-1 text-left",
                        aria_expanded: !collapsed(),
                        onclick: move |_| collapsed.set(!collapsed()),
                        span { class: "flex size-4 shrink-0 items-center justify-center",
                            span { class: "size-2 rounded-full {group.dot}" }
                        }
                        h2 { class: "truncate text-[11px] font-medium text-foreground/85", {translate_humanized(&stage.name)} }
                        span { class: "text-[10px] tabular-nums text-muted-foreground/75", "{sessions.len()}" }
                    }
                }
                if !group.archivable.is_empty() || !group.restorable.is_empty() {
                    div { class: "ml-auto opacity-0 transition-opacity group-hover/session-section:opacity-100 focus-within:opacity-100",
                        SessionArchiveAllMenu {
                            targets: group.archivable.clone(),
                            restorable: group.restorable.clone(),
                            collapsed: collapsed(),
                            on_toggle: move |_| collapsed.set(!collapsed()),
                        }
                    }
                }
            }
                }
                ContextMenuContent { SessionGroupMenuItems {
                        context: true,
                        targets: group.archivable.clone(), restorable: group.restorable.clone(),
                        collapsed: collapsed(),
                        on_toggle: move |_| collapsed.set(!collapsed()),
                    }
                }
            }
            SessionGroupContents {
                view,
                collapsed: collapsed(),
                stage: stage.id,
                sessions,
                repositories,
                selection,
                visible,
                total,
                on_more: move |event| pager.load_more(event, total),
                manual: preview.is_some(),
                on_manual_more: move |_| pager.more(total),
            }
        }
    }
}

#[component]
fn SessionGroupContents(
    view: ManagerView,
    collapsed: bool,
    stage: String,
    sessions: Vec<SessionSummary>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    visible: usize,
    total: usize,
    on_more: EventHandler<Event<VisibleData>>,
    manual: bool,
    on_manual_more: EventHandler<()>,
) -> Element {
    let repository_ready = repositories.ready;
    let repository_index = use_memo(use_reactive((&repositories,), |(repositories,)| {
        let mut index = HashMap::with_capacity(repositories.sessions.len());
        for repository in repositories.sessions {
            index.insert(repository.id.clone(), repository);
        }
        index
    }));
    let items_class = if view == ManagerView::List {
        "space-y-px pt-0.5"
    } else {
        "mt-1 space-y-1"
    };
    rsx! {
        Collapsible { expanded: !collapsed,
            div { class: "{items_class}",
                for session in sessions.into_iter().take(visible) {
                    SessionItem {
                        key: "{RowIdentity::of(&session).key()}",
                        view,
                        repository: repository_index.read().get(&session.id).cloned(),
                        repository_ready,
                        stage: stage.clone(),
                        selection,
                        session,
                    }
                }
                if visible < total {
                    if manual {
                        button { class: "mt-1 flex h-8 w-full items-center justify-center rounded-md text-xs text-muted-foreground hover:bg-foreground/[0.045] hover:text-foreground",
                            onclick: move |_| on_manual_more.call(()),
                            {translate("common-show-more")}
                        }
                    } else {
                        div { class: "h-1", onvisible: move |event| on_more.call(event) }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn SessionItem(
    view: ManagerView,
    session: SessionSummary,
    repository: Option<SessionRepository>,
    repository_ready: bool,
    stage: String,
    selection: Option<SessionSelection>,
) -> Element {
    let stage_catalog = use_context::<Memo<Vec<StageSummary>>>();
    let stages = stage_catalog.read();
    let leaving = use_context::<SessionMutations>().is_leaving(&session.id);
    let presentation = SessionPresentation::new(&session, repository, &stages, &stage);
    let resume = ResumeTarget::from(&session);
    let menu_title = presentation.title.clone();
    let collapse_class = if leaving {
        "pointer-events-none".to_string()
    } else {
        String::new()
    };
    rsx! {
        Collapse { leaving, class: collapse_class,
            SessionRowMenu { session: session.clone(), title: menu_title,
            if view == ManagerView::List {
                SessionListItem { session, presentation, resume, repository_ready, selection, leaving }
            } else {
                SessionBoardItem { session, presentation, resume, repository_ready, selection, leaving }
            }
            }
        }
    }
}

#[component]
fn SessionSelectionToggle(selection: SessionSelection, id: String, size: String) -> Element {
    let state: Signal<ManagerUiState> = selection.0;
    let selected = state.read().selected_ids.contains(&id);
    let visibility = if selected {
        "opacity-100"
    } else {
        "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
    };
    rsx! {
        div {
            class: "flex {size} shrink-0 items-center justify-center transition-opacity {visibility}",
            onclick: move |event: MouseEvent| event.stop_propagation(),
            Checkbox {
                checked: selected,
                tone: CheckboxTone::Neutral,
                aria_label: translate("common-select"),
                on_checked_change: move |checked| selection.toggle(id.clone(), checked),
            }
        }
    }
}

#[component]
pub(super) fn SessionListItem(
    session: SessionSummary,
    presentation: SessionPresentation,
    resume: ResumeTarget,
    repository_ready: bool,
    selection: Option<SessionSelection>,
    leaving: bool,
) -> Element {
    let open_session = resume.clone();
    rsx! {
        div {
            class: "group relative flex min-h-11 cursor-pointer items-center gap-2 rounded-md px-2.5 py-1 text-xs transition-colors hover:bg-foreground/[0.03]",
            onclick: move |event| {
                if !leaving {
                    open_session.click(&event);
                }
            },
            if let Some(selection) = selection {
                SessionSelectionToggle { selection, id: session.id.clone(), size: "size-4".to_string() }
            }
            IdentityOrb {
                seed: session.id.clone(),
                alt: presentation.title.clone(),
                class: "size-4".to_string(),
            }
            SessionIdPill { label: presentation.compact_id.clone(), title: session.sid.clone() }
            span { class: "flex size-4 shrink-0 items-center justify-center",
                span { class: "size-2 rounded-full {presentation.stage_dot}" }
            }
            div { class: "min-w-0 flex-1",
                div { class: "truncate font-medium text-foreground/90", "{presentation.title}" }
                if let Some(plan) = session.plan_summary.as_ref().filter(|plan| plan.total > 0) {
                    div { class: "flex min-w-0 items-center gap-1.5 text-[10px] leading-4 text-muted-foreground/75",
                        span { class: "shrink-0 font-mono tabular-nums text-foreground/75",
                            "{plan.completed}/{plan.total}"
                        }
                        if let Some(current) = plan.current_item.as_deref() {
                            span { class: "text-muted-foreground/45", "·" }
                            span { class: "min-w-0 truncate", "{current}" }
                        }
                    }
                } else if !presentation.preview.is_empty() {
                    div { class: "truncate text-[10px] leading-4 text-muted-foreground/60", "{presentation.preview}" }
                }
            }
            div { class: "flex min-w-0 shrink-0 items-center gap-1.5",
                AgentThumbnail {
                    src: presentation.agent.icon.clone(),
                    seed: presentation.agent.id.clone(),
                    background: presentation.agent.color.clone(),
                    alt: presentation.agent.name.clone(),
                    class: "size-4 shrink-0 text-[5px]".to_string(),
                }
                div { class: "hidden min-w-0 sm:flex",
                    SessionContextView {
                        context: presentation.context.clone(),
                        loading: !repository_ready,
                    }
                }
                if presentation.runtime.visible {
                    MetadataPill {
                        dot: presentation.runtime.dot.to_string(),
                        label: RuntimeVisual::label(&session.runtime),
                    }
                }
                time { class: "w-10 text-right text-[10px] tabular-nums text-muted-foreground/65", "{presentation.updated}" }
            }
            SessionActions {
                resume,
                editor_url: presentation.context.editor_url,
                git_url: presentation.context.git_url,
            }
        }
    }
}

#[component]
pub(super) fn SessionBoardItem(
    session: SessionSummary,
    presentation: SessionPresentation,
    resume: ResumeTarget,
    repository_ready: bool,
    selection: Option<SessionSelection>,
    leaving: bool,
) -> Element {
    let open_session = resume.clone();
    rsx! {
        article {
            class: "group relative cursor-pointer rounded-lg border border-border/60 bg-card/55 px-2.5 py-2.5 transition-colors hover:border-foreground/20 hover:bg-card",
            onclick: move |event| {
                if !leaving {
                    open_session.click(&event);
                }
            },
            div { class: "flex items-start gap-2",
                if let Some(selection) = selection {
                    SessionSelectionToggle { selection, id: session.id.clone(), size: "size-5".to_string() }
                }
                IdentityOrb {
                    seed: session.id.clone(),
                    alt: presentation.title.clone(),
                    class: "size-5".to_string(),
                }
                div { class: "min-w-0 flex-1",
                    div { class: "truncate text-xs font-medium text-foreground/90", "{presentation.title}" }
                    if !presentation.agent.name.is_empty() {
                        div { class: "truncate text-[10px] text-muted-foreground/65", "{presentation.agent.name}" }
                    }
                }
            }
            if let Some(plan) = session.plan_summary.as_ref().filter(|plan| plan.total > 0) {
                div { class: "mt-1.5 flex min-w-0 items-center gap-1.5 rounded-md border border-border/50 bg-background/60 px-2 py-1 text-[10px] text-muted-foreground",
                    span { class: "shrink-0 font-mono tabular-nums text-foreground/80",
                        "{plan.completed}/{plan.total}"
                    }
                    if let Some(current) = plan.current_item.as_deref() {
                        span { class: "text-muted-foreground/45", "·" }
                        span { class: "min-w-0 truncate", "{current}" }
                    }
                }
            } else if !presentation.preview.is_empty() {
                p { class: "mt-1 max-h-8 overflow-hidden text-[10px] leading-4 text-muted-foreground/65", "{presentation.preview}" }
            }
            div { class: "mt-2 flex min-w-0 flex-wrap items-center gap-1.5",
                AgentThumbnail {
                    src: presentation.agent.icon.clone(),
                    seed: presentation.agent.id.clone(),
                    background: presentation.agent.color.clone(),
                    alt: presentation.agent.name.clone(),
                    class: "size-4 shrink-0 text-[5px]".to_string(),
                }
                if presentation.runtime.visible {
                    MetadataPill { dot: presentation.runtime.dot.to_string(), label: RuntimeVisual::label(&session.runtime) }
                }
                SessionContextView {
                    context: presentation.context.clone(),
                    loading: !repository_ready,
                }
            }
            div { class: "mt-2 flex h-7 items-center gap-1.5 text-[10px] text-muted-foreground/70",
                time { class: "tabular-nums", "{presentation.updated}" }
                div { class: "flex-1" }
                SessionActions {
                    resume,
                    editor_url: presentation.context.editor_url.clone(),
                    git_url: presentation.context.git_url.clone(),
                }
            }
        }
    }
}
