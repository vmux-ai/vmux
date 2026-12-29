use std::collections::{HashMap, HashSet};

use dioxus::prelude::*;
use vmux_session::{SessionSummary, StageSummary};
use vmux_ui::components::context_menu::{ContextMenu, ContextMenuContent, ContextMenuTrigger};
use vmux_ui::components::manager::ManagerView;
use vmux_ui::components::motion::Collapsible;
use vmux_ui::components::sheet::SheetHeaderChevron;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::primitives::Attributes;

use super::super::manager_controller::*;
use super::super::manager_model::*;
use super::actions::{SessionArchiveAllMenu, SessionGroupMenuItems};
use super::items::SessionItem;
use super::virtual_plan::{
    SESSION_BOARD_CARD_HEIGHT, SESSION_BOARD_OVERSCAN, SESSION_DEFAULT_VIEWPORT,
    SESSION_LIST_ROW_HEIGHT, SESSION_OVERSCAN, SessionBoardVirtualPlan, SessionGroupHeaderRow,
    SessionListVirtualPlan,
};
use crate::event::SessionRepositories;

struct GroupViewState {
    collapsed: HashSet<String>,
    preview_limits: HashMap<String, usize>,
}

#[component]
fn SessionsList(
    groups: Vec<StageGroup>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    preview: Option<usize>,
    scrollable: bool,
    mut view_state: Signal<GroupViewState>,
) -> Element {
    let repository_ready = repositories.ready;
    let repository_index = use_memo(use_reactive((&repositories,), |(repositories,)| {
        let mut index = HashMap::with_capacity(repositories.sessions.len());
        for repository in repositories.sessions {
            index.insert(repository.id.clone(), repository);
        }
        index
    }));
    let selected_ids = selection
        .map(|selection| selection.0.read().selected_ids.clone())
        .unwrap_or_default();
    let plan = {
        let state = view_state.read();
        SessionListVirtualPlan::from((
            groups.as_slice(),
            &state.collapsed,
            &selected_ids,
            preview,
            &state.preview_limits,
        ))
    };
    let rows = plan.rows;
    let row_count = rows.len();
    let list_class = if scrollable || preview.is_none() {
        "min-h-0 flex-1 max-h-none! w-full p-2"
    } else {
        "w-full p-2"
    };

    rsx! {
        VirtualList {
            id: "sessions-virtual-list".to_string(),
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            class: list_class.to_string(),
            item_count: row_count,
            item_height: SESSION_LIST_ROW_HEIGHT,
            viewport_height: SESSION_DEFAULT_VIEWPORT,
            overscan: SESSION_OVERSCAN,
            measured_heights: plan.measured_heights,
            sticky_indices: plan.sticky_indices,
            pinned_indices: plan.pinned_indices,
            scroll_align: VirtualScrollAlign::Auto,
            render_row: move |vrow: VirtualListRow| {
                let Some(row) = rows.get(vrow.index) else {
                    return rsx! {};
                };
                if let Some(header) = &row.header {
                    let stage_id = header.stage.id.clone();
                    return rsx! {
                        div { class: "px-1",
                            SessionGroupHeader {
                                header: header.clone(),
                                on_toggle: move |_| {
                                    let mut state = view_state.write();
                                    if !state.collapsed.remove(&stage_id) {
                                        state.collapsed.insert(stage_id.clone());
                                    }
                                },
                            }
                        }
                    };
                }
                if let Some(item) = &row.item {
                    return rsx! {
                        div { class: "px-1 py-px",
                            SessionItem {
                                key: "{RowIdentity::from(&item.session)}",
                                view: ManagerView::List,
                                repository: repository_index.read().get(&item.session.id).cloned(),
                                repository_ready,
                                stage: item.stage.clone(),
                                selection,
                                session: item.session.clone(),
                            }
                        }
                    };
                }
                if let Some(show_more) = &row.show_more {
                    let stage_id = show_more.stage.clone();
                    let remaining = show_more.remaining;
                    return rsx! {
                        div { class: "px-1",
                            button {
                                r#type: "button",
                                class: "flex h-8 w-full items-center justify-center rounded-md text-xs text-muted-foreground hover:bg-foreground/[0.045] hover:text-foreground",
                                onclick: move |_| {
                                    let mut state = view_state.write();
                                    let current = state
                                        .preview_limits
                                        .get(&stage_id)
                                        .copied()
                                        .unwrap_or_else(|| preview.unwrap_or(1).max(1));
                                    let total = current.saturating_add(remaining);
                                    let step = preview.unwrap_or(1).max(1);
                                    state.preview_limits.insert(
                                        stage_id.clone(),
                                        current.saturating_add(step).min(total),
                                    );
                                },
                                {translate("common-show-more")}
                            }
                        }
                    };
                }
                rsx! {}
            },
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
    view_state: Signal<GroupViewState>,
) -> Element {
    rsx! {
        div { class: if scrollable { "min-h-0 flex-1 overflow-auto px-2 pb-2" } else { "shrink-0 px-2 pb-2" },
            div { class: "flex min-h-full w-max items-start gap-2",
                for group in groups {
                    if !group.sessions.is_empty() {
                        SessionBoardColumn {
                            key: "{group.stage.id}",
                            stage: group.stage,
                            sessions: group.sessions,
                            repositories: repositories.clone(),
                            selection,
                            preview,
                            view_state,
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
    let view_state = use_signal(move || {
        let mut collapsed = HashSet::new();
        if preview.is_some() {
            collapsed.insert("stale".to_string());
        }
        GroupViewState {
            collapsed,
            preview_limits: HashMap::new(),
        }
    });
    let selection = try_consume_context::<SessionSelection>();
    if view == ManagerView::List {
        return rsx! { SessionsList { groups, repositories, selection, preview, scrollable, view_state } };
    }
    rsx! { SessionsBoard { groups, repositories, selection, preview, scrollable, view_state } }
}

#[component]
fn SessionGroupHeader(header: SessionGroupHeaderRow, on_toggle: EventHandler<()>) -> Element {
    let collapsed = header.collapsed;
    let stage = header.stage;
    let group = header.presentation;
    let total = header.total;
    rsx! {
        ContextMenu {
            attributes: Vec::from(Attributes::new().class("contents")),
            ContextMenuTrigger {
                attributes: Vec::from(
                    Attributes::new()
                        .class("contents")
                        .attr("aria-label", translate_humanized(&stage.name)),
                ),
                header { class: "group/session-section sticky top-0 z-10 flex h-8 w-full items-center gap-2 bg-background px-1 text-left",
                    div { class: "flex h-7 w-fit max-w-full min-w-0 items-center gap-1 px-1",
                        SheetHeaderChevron {
                            expanded: !collapsed,
                            label: if collapsed { translate("common-expand") } else { translate("common-collapse") },
                            onclick: move |event: MouseEvent| {
                                event.stop_propagation();
                                on_toggle.call(());
                            },
                        }
                        button {
                            r#type: "button",
                            class: "flex min-w-0 items-center gap-2 pr-1 text-left",
                            aria_expanded: !collapsed,
                            onclick: move |_| on_toggle.call(()),
                            span { class: "flex size-4 shrink-0 items-center justify-center",
                                span { class: "size-2 rounded-full {group.dot}" }
                            }
                            h2 { class: "truncate text-[11px] font-medium text-foreground/85", {translate_humanized(&stage.name)} }
                            span { class: "text-[10px] tabular-nums text-muted-foreground/75", "{total}" }
                        }
                    }
                    if !group.archivable.is_empty() || !group.restorable.is_empty() {
                        div { class: "ml-auto opacity-0 transition-opacity group-hover/session-section:opacity-100 focus-within:opacity-100",
                            SessionArchiveAllMenu {
                                targets: group.archivable.clone(),
                                restorable: group.restorable.clone(),
                                collapsed,
                                on_toggle,
                            }
                        }
                    }
                }
            }
            ContextMenuContent {
                SessionGroupMenuItems {
                    context: true,
                    targets: group.archivable.clone(),
                    restorable: group.restorable.clone(),
                    collapsed,
                    on_toggle,
                }
            }
        }
    }
}

#[component]
fn SessionBoardColumn(
    stage: StageSummary,
    sessions: Vec<SessionSummary>,
    repositories: SessionRepositories,
    selection: Option<SessionSelection>,
    preview: Option<usize>,
    mut view_state: Signal<GroupViewState>,
) -> Element {
    let total = sessions.len();
    let group = use_memo(use_reactive((&stage, &sessions), |(stage, sessions)| {
        StageGroupPresentation::from((&stage, sessions.as_slice()))
    }));
    let (collapsed, limit) = {
        let state = view_state.read();
        let is_collapsed = state.collapsed.contains(&stage.id);
        let limit = preview.map(|step| {
            state
                .preview_limits
                .get(&stage.id)
                .copied()
                .unwrap_or_else(|| step.max(1))
        });
        (is_collapsed, limit)
    };
    let header = SessionGroupHeaderRow {
        stage: stage.clone(),
        presentation: group.read().clone(),
        total,
        collapsed,
    };
    let repository_ready = repositories.ready;
    let repository_index = use_memo(use_reactive((&repositories,), |(repositories,)| {
        let mut index = HashMap::with_capacity(repositories.sessions.len());
        for repository in repositories.sessions {
            index.insert(repository.id.clone(), repository);
        }
        index
    }));
    let selected_ids = selection
        .map(|selection| selection.0.read().selected_ids.clone())
        .unwrap_or_default();
    let plan = SessionBoardVirtualPlan::from((sessions.as_slice(), &selected_ids, limit));
    let visible = plan.visible_count;
    let stage_id = stage.id.clone();
    let toggle_stage_id = stage.id.clone();
    let more_stage_id = stage.id.clone();

    rsx! {
        section { class: "group/session-section w-[min(20rem,calc(100vw-2rem))] shrink-0 px-1 pb-1",
            SessionGroupHeader {
                header,
                on_toggle: move |_| {
                    let mut state = view_state.write();
                    if !state.collapsed.remove(&toggle_stage_id) {
                        state.collapsed.insert(toggle_stage_id.clone());
                    }
                },
            }
            Collapsible { expanded: !collapsed,
                div { class: "mt-1",
                    VirtualList {
                        id: format!("sessions-board-column-{}", stage.id),
                        role: "list".to_string(),
                        item_role: "listitem".to_string(),
                        item_count: visible,
                        item_height: SESSION_BOARD_CARD_HEIGHT,
                        viewport_height: SESSION_DEFAULT_VIEWPORT,
                        overscan: SESSION_BOARD_OVERSCAN,
                        measure_dynamic: true,
                        pinned_indices: plan.pinned_indices,
                        scroll_align: VirtualScrollAlign::Auto,
                        render_row: move |vrow: VirtualListRow| {
                            let Some(session) = sessions.get(vrow.index) else {
                                return rsx! {};
                            };
                            rsx! {
                                div { class: "pb-1",
                                    SessionItem {
                                        key: "{RowIdentity::from(session)}",
                                        view: ManagerView::Grid,
                                        repository: repository_index.read().get(&session.id).cloned(),
                                        repository_ready,
                                        stage: stage_id.clone(),
                                        selection,
                                        session: session.clone(),
                                    }
                                }
                            }
                        },
                    }
                    if visible < total {
                        button {
                            r#type: "button",
                            class: "mt-1 flex h-8 w-full items-center justify-center rounded-md text-xs text-muted-foreground hover:bg-foreground/[0.045] hover:text-foreground",
                            onclick: move |_| {
                                let step = preview.unwrap_or(1).max(1);
                                let next = visible.saturating_add(step).min(total);
                                view_state.write().preview_limits.insert(more_stage_id.clone(), next);
                            },
                            {translate("common-show-more")}
                        }
                    }
                }
            }
        }
    }
}
