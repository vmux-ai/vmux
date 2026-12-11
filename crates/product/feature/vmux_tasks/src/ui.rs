#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::manager::ManagerPage;
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::use_ime_guard;

use crate::{
    TaskFormState, TaskItem, TaskViewMode, TasksFilterCycleRequest, TasksFormCloseRequest,
    TasksFormOpenRequest, TasksFormSubmitRequest, TasksFormUpdateRequest,
    TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest, TasksUiState,
    TasksUpdatePriorityRequest, TasksUpdateStatusRequest, TasksViewModeRequest,
};
use kanban::TasksKanbanView;
use list::TasksListView;

mod kanban;
mod list;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::TasksUiState],
    subtree
)]
pub(crate) struct TasksPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let ime = use_ime_guard();
    let state = use_ui_state::<TasksUiState>().state;
    let current = state();
    let form = current.form.clone();
    let form_open = form.open;

    let visible: Vec<TaskItem> = current
        .tasks
        .iter()
        .filter(|task| {
            current
                .active_cycle
                .as_ref()
                .is_none_or(|cycle| &task.cycle == cycle)
        })
        .cloned()
        .collect();
    let visible_keys = visible.clone();
    let selected_id = current.selected_id.clone();
    let selected_for_keys = selected_id.clone();

    rsx! {
        document::Title { {translate("tasks-title")} }
        ManagerPage {
            div {
                class: "flex h-full min-h-0 flex-1 flex-col bg-background text-foreground outline-none",
                tabindex: "0",
                oncompositionstart: move |_| ime.start(),
                oncompositionend: move |_| ime.commit(),
                onkeydown: move |event: KeyboardEvent| {
                    if ime.swallows(&event) {
                        return;
                    }
                    let mods = event.modifiers();
                    if mods.meta() || mods.ctrl() || mods.alt() {
                        return;
                    }
                    if form_open {
                        if event.key() == Key::Escape {
                            let _ = send(&TasksFormCloseRequest);
                        }
                        return;
                    }
                    let selected_task = selected_for_keys
                        .as_deref()
                        .and_then(|id| visible_keys.iter().find(|t| t.id == id))
                        .or_else(|| visible_keys.first());
                    match event.key() {
                        Key::Character(ref ch) if ch.eq_ignore_ascii_case("c") => {
                            event.prevent_default();
                            let _ = send(&TasksFormOpenRequest);
                        }
                        Key::Character(ref ch) if ch.eq_ignore_ascii_case("s") => {
                            if let Some(task) = selected_task {
                                event.prevent_default();
                                let _ = send(&TasksUpdateStatusRequest {
                                    task_id: task.id.clone(),
                                    status: task.status.next(),
                                });
                            }
                        }
                        Key::Character(ref ch) if ch.eq_ignore_ascii_case("p") => {
                            if let Some(task) = selected_task {
                                event.prevent_default();
                                let _ = send(&TasksUpdatePriorityRequest {
                                    task_id: task.id.clone(),
                                    priority: task.priority.next(),
                                });
                            }
                        }
                        Key::Enter => {
                            if let Some(task) = selected_task {
                                event.prevent_default();
                                let _ = send(&TasksLaunchSessionRequest {
                                    task_id: task.id.clone(),
                                });
                            }
                        }
                        Key::Character(ref ch) if ch == "1" => {
                            let _ = send(&TasksViewModeRequest { mode: TaskViewMode::Kanban });
                        }
                        Key::Character(ref ch) if ch == "2" => {
                            let _ = send(&TasksViewModeRequest { mode: TaskViewMode::List });
                        }
                        Key::Character(ref ch) if ch == "3" => {
                            let _ = send(&TasksViewModeRequest { mode: TaskViewMode::Cycle });
                        }
                        Key::ArrowDown => {
                            if let Some(task) = selected_task
                                && let Some(pos) = visible_keys.iter().position(|t| t.id == task.id)
                                && let Some(next) = visible_keys.get(pos + 1)
                            {
                                event.prevent_default();
                                let _ = send(&TasksSelectRequest { task_id: Some(next.id.clone()) });
                            }
                        }
                        Key::ArrowUp => {
                            if let Some(task) = selected_task
                                && let Some(pos) = visible_keys.iter().position(|t| t.id == task.id)
                                && let Some(prev) = pos.checked_sub(1).and_then(|i| visible_keys.get(i))
                            {
                                event.prevent_default();
                                let _ = send(&TasksSelectRequest { task_id: Some(prev.id.clone()) });
                            }
                        }
                        _ => {}
                    }
                },
                PageBreadcrumbs { state: current.address.clone() }
                header {
                    class: "flex flex-wrap items-center gap-2 border-b border-border/50 px-4 py-2.5",
                    onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                    h1 { class: "text-sm font-semibold tracking-tight", {translate("tasks-title")} }
                    span { class: "rounded-full border border-border/60 bg-card/70 px-2 py-0.5 text-[10px] tabular-nums text-muted-foreground",
                        {translate_with("common-items", &[("count", TranslationValue::Number(visible.len() as i64))])}
                    }
                    div { class: "ml-2 flex items-center gap-0.5 rounded-lg border border-border/60 bg-card/60 p-0.5 text-[11px]",
                        for (mode, key) in [
                            (TaskViewMode::Kanban, "tasks-view-kanban"),
                            (TaskViewMode::List, "tasks-view-list"),
                            (TaskViewMode::Cycle, "tasks-view-cycle"),
                        ] {
                            button {
                                key: "{key}",
                                r#type: "button",
                                class: if current.view_mode == mode {
                                    "rounded-md bg-foreground/[0.08] px-2.5 py-1 font-medium text-foreground"
                                } else {
                                    "rounded-md px-2.5 py-1 text-muted-foreground hover:text-foreground"
                                },
                                onclick: move |_| {
                                    let _ = send(&TasksViewModeRequest { mode });
                                },
                                {translate(key)}
                            }
                        }
                    }
                    if !current.cycles.is_empty() {
                        div { class: "flex items-center gap-1",
                            button {
                                r#type: "button",
                                class: if current.active_cycle.is_none() {
                                    "rounded-full border border-border bg-foreground/[0.07] px-2 py-0.5 text-[10px] font-medium text-foreground"
                                } else {
                                    "rounded-full border border-border/50 px-2 py-0.5 text-[10px] text-muted-foreground hover:text-foreground"
                                },
                                onclick: move |_| {
                                    let _ = send(&TasksFilterCycleRequest { cycle: None });
                                },
                                {translate("tasks-all-cycles")}
                            }
                            for cycle in current.cycles.iter() {
                                {
                                    let cycle_val = cycle.clone();
                                    let active = current.active_cycle.as_deref() == Some(cycle.as_str());
                                    rsx! {
                                        button {
                                            key: "{cycle}",
                                            r#type: "button",
                                            class: if active {
                                                "rounded-full border border-border bg-foreground/[0.07] px-2 py-0.5 text-[10px] font-medium text-foreground"
                                            } else {
                                                "rounded-full border border-border/50 px-2 py-0.5 text-[10px] text-muted-foreground hover:text-foreground"
                                            },
                                            onclick: move |_| {
                                                let _ = send(&TasksFilterCycleRequest { cycle: Some(cycle_val.clone()) });
                                            },
                                            "{cycle}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "min-w-0 flex-1" }
                    span { class: "hidden text-[10px] text-muted-foreground lg:inline",
                        {translate("tasks-shortcuts-hint")}
                    }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Ghost,
                        onclick: move |_| {
                            let _ = send(&TasksRefreshRequest { root: None });
                        },
                        LineIconView { icon: LineIcon::RefreshCw, class: "size-3.5".to_string() }
                    }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        onclick: move |_| {
                            let _ = send(&TasksFormOpenRequest);
                        },
                        LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
                        {translate("tasks-new")}
                    }
                }
                if form_open {
                    TaskCreateForm { form }
                }
                if let Some(error) = current.error {
                    div { class: "border-b border-destructive/30 bg-destructive/10 px-4 py-2 text-xs text-destructive", "{error}" }
                }
                match current.view_mode {
                    TaskViewMode::Kanban => rsx! {
                        TasksKanbanView { tasks: visible, selected_id }
                    },
                    TaskViewMode::List | TaskViewMode::Cycle => rsx! {
                        TasksListView {
                            tasks: visible,
                            selected_id,
                            grouped_by_cycle: current.view_mode == TaskViewMode::Cycle,
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn TaskCreateForm(form: TaskFormState) -> Element {
    let title_form = form.clone();
    let cycle_form = form.clone();
    let prio_form = form.clone();
    let desc_form = form.clone();
    rsx! {
        div { class: "border-b border-border/50 bg-card/50 px-4 py-3",
            div { class: "mx-auto flex max-w-3xl flex-col gap-2",
                div { class: "flex flex-wrap items-center gap-2",
                    input {
                        class: "h-8 min-w-48 flex-1 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
                        placeholder: translate("tasks-title-placeholder"),
                        autofocus: true,
                        value: "{form.title}",
                        oninput: move |event| {
                            let _ = send(&TasksFormUpdateRequest {
                                title: event.value(),
                                description: title_form.description.clone(),
                                priority: title_form.priority,
                                cycle: title_form.cycle.clone(),
                            });
                        },
                    }
                    input {
                        class: "h-8 w-32 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
                        placeholder: translate("tasks-cycle-placeholder"),
                        value: "{form.cycle}",
                        oninput: move |event| {
                            let _ = send(&TasksFormUpdateRequest {
                                title: cycle_form.title.clone(),
                                description: cycle_form.description.clone(),
                                priority: cycle_form.priority,
                                cycle: event.value(),
                            });
                        },
                    }
                    button {
                        r#type: "button",
                        class: "h-8 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground hover:bg-foreground/[0.04]",
                        onclick: move |_| {
                            let _ = send(&TasksFormUpdateRequest {
                                title: prio_form.title.clone(),
                                description: prio_form.description.clone(),
                                priority: prio_form.priority.next(),
                                cycle: prio_form.cycle.clone(),
                            });
                        },
                        {translate(form.priority.label_id())}
                    }
                }
                div { class: "flex items-center gap-2",
                    input {
                        class: "h-8 flex-1 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
                        placeholder: translate("tasks-description-placeholder"),
                        value: "{form.description}",
                        oninput: move |event| {
                            let _ = send(&TasksFormUpdateRequest {
                                title: desc_form.title.clone(),
                                description: event.value(),
                                priority: desc_form.priority,
                                cycle: desc_form.cycle.clone(),
                            });
                        },
                    }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Ghost,
                        onclick: move |_| {
                            let _ = send(&TasksFormCloseRequest);
                        },
                        {translate("common-cancel")}
                    }
                    Button {
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        onclick: move |_| {
                            let _ = send(&TasksFormSubmitRequest);
                        },
                        {translate("common-add")}
                    }
                }
            }
        }
    }
}
