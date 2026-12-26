#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::components::form_field::{FieldLayout, FormField, FormFooter, FormSection};
use vmux_ui::components::manager::ManagerPage;
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::components::status_bar::{StatusBar, StatusBarItem, StatusDotTone};
use vmux_ui::components::tab_strip::{TabStrip, TabStripItem};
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
    let visible_count = visible.len();
    let active_cycle_label = current
        .active_cycle
        .clone()
        .unwrap_or_else(|| translate("tasks-all-cycles"));
    let selected_id = current.selected_id.clone();
    let selected_for_keys = selected_id.clone();
    let active_tab_id = match current.view_mode {
        TaskViewMode::Kanban => "kanban",
        TaskViewMode::List => "list",
        TaskViewMode::Cycle => "cycle",
    };
    let view_tabs = vec![
        TabStripItem {
            id: "kanban".into(),
            label: translate("tasks-view-kanban"),
            active: current.view_mode == TaskViewMode::Kanban,
            ..Default::default()
        },
        TabStripItem {
            id: "list".into(),
            label: translate("tasks-view-list"),
            active: current.view_mode == TaskViewMode::List,
            ..Default::default()
        },
        TabStripItem {
            id: "cycle".into(),
            label: translate("tasks-view-cycle"),
            active: current.view_mode == TaskViewMode::Cycle,
            ..Default::default()
        },
    ];

    rsx! {
        document::Title { {translate("tasks-title")} }
        ManagerPage {
            PaneErrorBoundary {
                title: translate("tasks-title"),
                class: "flex-1".to_string(),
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
                    TabStrip {
                        items: view_tabs,
                        active_id: Some(active_tab_id.to_string()),
                        aria_label: translate("tasks-title"),
                        class: "ml-2 border-b-0 bg-transparent px-0 py-0".to_string(),
                        on_select: move |id: String| {
                            let mode = match id.as_str() {
                                "list" => TaskViewMode::List,
                                "cycle" => TaskViewMode::Cycle,
                                _ => TaskViewMode::Kanban,
                            };
                            let _ = send(&TasksViewModeRequest { mode });
                        },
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
                    div { class: "border-b border-border/50 px-4 py-2",
                        NoticeBanner {
                            tone: NoticeTone::Error,
                            title: error,
                            compact: true,
                        }
                    }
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
                StatusBar {
                    aria_label: translate("tasks-title"),
                    leading: rsx! {
                        StatusBarItem {
                            label: translate_with(
                                "common-items",
                                &[("count", TranslationValue::Number(visible_count as i64))],
                            ),
                            tone: Some(if visible_count > 0 {
                                StatusDotTone::Success
                            } else {
                                StatusDotTone::Neutral
                            }),
                        }
                        StatusBarItem {
                            label: active_cycle_label,
                            active: current.active_cycle.is_some(),
                        }
                    },
                    trailing: rsx! {
                        StatusBarItem {
                            label: translate("tasks-shortcuts-hint"),
                        }
                    },
                }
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
    let has_title = !form.title.trim().is_empty();
    let dirty = has_title || !form.cycle.trim().is_empty() || !form.description.trim().is_empty();
    rsx! {
        div {
            class: "border-b border-border/50 bg-card/50 px-4 py-3",
            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            div { class: "mx-auto max-w-3xl overflow-hidden rounded-xl border border-border-subtle bg-card",
                FormSection {
                    title: translate("tasks-new"),
                    dirty,
                    class: "rounded-none border-0 bg-transparent p-3.5".to_string(),
                    div { class: "grid grid-cols-1 gap-3 pt-1 sm:grid-cols-3",
                        FormField {
                            label: translate("tasks-title-placeholder"),
                            html_for: "tasks-new-title".to_string(),
                            layout: FieldLayout::Stacked,
                            required: true,
                            dirty: has_title,
                            class: "py-0 sm:col-span-2".to_string(),
                            input {
                                id: "tasks-new-title",
                                class: "h-8 w-full rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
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
                        }
                        FormField {
                            label: translate("tasks-cycle-placeholder"),
                            html_for: "tasks-new-cycle".to_string(),
                            layout: FieldLayout::Stacked,
                            dirty: !form.cycle.trim().is_empty(),
                            class: "py-0".to_string(),
                            div { class: "flex items-center gap-1.5",
                                input {
                                    id: "tasks-new-cycle",
                                    class: "h-8 min-w-0 flex-1 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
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
                                    class: "h-8 shrink-0 rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground hover:bg-foreground/[0.04]",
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
                        }
                    }
                    FormField {
                        label: translate("tasks-description-placeholder"),
                        html_for: "tasks-new-description".to_string(),
                        layout: FieldLayout::Stacked,
                        dirty: !form.description.trim().is_empty(),
                        class: "pt-2.5 pb-0".to_string(),
                        input {
                            id: "tasks-new-description",
                            class: "h-8 w-full rounded-md border border-border/70 bg-background px-2.5 text-xs text-foreground outline-none focus:border-foreground/40",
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
                    }
                }
                FormFooter {
                    dirty,
                    valid: has_title,
                    require_dirty: false,
                    submit_label: translate("common-add"),
                    reset_label: translate("common-cancel"),
                    on_submit: move |_| {
                        let _ = send(&TasksFormSubmitRequest);
                    },
                    extra: rsx! {
                        Button {
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            onclick: move |_| {
                                let _ = send(&TasksFormCloseRequest);
                            },
                            {translate("common-cancel")}
                        }
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{DynamicNode, ScopeId, TemplateAttribute, TemplateNode, VNode, VirtualDom};

    fn template_has_attr(nodes: &[TemplateNode], expected: &str) -> bool {
        for node in nodes {
            if let TemplateNode::Element {
                attrs, children, ..
            } = node
            {
                let matched = attrs.iter().any(|attr| match attr {
                    TemplateAttribute::Static { name, .. } => *name == expected,
                    TemplateAttribute::Dynamic { .. } => false,
                });
                if matched || template_has_attr(children, expected) {
                    return true;
                }
            }
        }
        false
    }

    fn vnode_has_attr(dom: &VirtualDom, node: &VNode, expected: &str) -> bool {
        if template_has_attr(node.template.roots, expected)
            || node
                .dynamic_attrs
                .iter()
                .any(|attrs| attrs.iter().any(|attr| attr.name == expected))
        {
            return true;
        }
        for (index, dynamic) in node.dynamic_nodes.iter().enumerate() {
            match dynamic {
                DynamicNode::Component(component) => {
                    if let Some(scope) = component.mounted_scope(index, node, dom)
                        && vnode_has_attr(dom, scope.root_node(), expected)
                    {
                        return true;
                    }
                }
                DynamicNode::Fragment(children) => {
                    if children
                        .iter()
                        .any(|child| vnode_has_attr(dom, child, expected))
                    {
                        return true;
                    }
                }
                DynamicNode::Text(_) | DynamicNode::Placeholder(_) => {}
            }
        }
        false
    }

    #[test]
    fn task_create_form_renders_shared_form_primitives() {
        let form = TaskFormState {
            open: true,
            title: "Audit shared UI".into(),
            ..Default::default()
        };
        let mut dom = VirtualDom::new_with_props(TaskCreateForm, TaskCreateFormProps { form });
        dom.rebuild_in_place();
        let root = dom.get_scope(ScopeId::ROOT).expect("root scope");
        assert!(vnode_has_attr(
            &dom,
            root.root_node(),
            "data-vmux-form-section"
        ));
        assert!(vnode_has_attr(&dom, root.root_node(), "data-slot"));
        assert!(vnode_has_attr(
            &dom,
            root.root_node(),
            "data-vmux-form-footer"
        ));
    }
}
