use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ui::components::filter::{FilterMenu, FilterOption};
use vmux_ui::components::manager::{ManagerSidebarItem, ManagerSidebarSection};
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::icon::LineIcon;

use super::super::manager_controller::*;
use super::super::manager_model::*;

#[component]
pub(super) fn SessionSearch(
    controls: SessionControls,
    filter_picker: SessionFilterPicker,
    presentation: Rc<ManagerPresentation>,
) -> Element {
    rsx! {
        vmux_ui::components::dropdown::Dropdown {
            open: presentation.filter_requested,
            keyboard_navigation: true,
            on_dismiss: move |_| controls.dismiss_filter(),
            vmux_ui::components::manager::ManagerSearchRow {
            vmux_ui::components::manager::ManagerSearch {
                value: controls.query(),
                placeholder: translate("sessions-search"),
                onsearch: move |query| controls.set_query(query),
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Backspace && controls.query().is_empty() {
                        controls.pop_filter();
                    }
                    if event.key() == Key::Escape {
                        controls.set_query(String::new());
                        controls.dismiss_filter();
                    }
                },
                suffix: rsx! {
                    vmux_ui::components::filter::FilterTrigger {
                        label: translate("common-filter"),
                        active: presentation.filter_requested,
                        onclick: move |_| filter_picker.toggle(controls),
                    }
                },
            }
            }
            if presentation.filter_requested {
                vmux_ui::components::dropdown::DropdownPopup { class: "w-72 p-0",
                    SessionFilterMenu {
                        groups: presentation.category_groups.clone(),
                        agents: presentation.agent_options.clone(),
                        projects: presentation.project_options.clone(),
                        needle: presentation.filter_needle.clone(),
                        step: filter_picker.filter_step(),
                        value: filter_picker.filter_value(),
                        onstep: move |step| filter_picker.select_step(controls, step),
                        onvalue: move |value| filter_picker.set_value(value),
                        onselect: move |filter| filter_picker.apply(controls, filter),
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn SessionCategories(
    groups: Vec<StageGroup>,
    selected: Option<String>,
    archived: bool,
    archived_count: usize,
    onselect: EventHandler<Option<String>>,
    onarchived: EventHandler<()>,
) -> Element {
    let inbox_count = groups
        .iter()
        .filter(|group| !group.stage.terminal)
        .map(|group| group.sessions.len())
        .sum();
    rsx! {
        div { class: "flex flex-col gap-3 pt-1",
            ManagerSidebarItem {
                label: translate("sessions-inbox"),
                count: inbox_count,
                selected: selected.is_none() && !archived,
                icon: LineIcon::MessagesRound,
                onclick: move |_| onselect.call(None),
            }
            ManagerSidebarSection { title: translate("common-status"),
                for group in groups {
                    if !group.sessions.is_empty() {
                        ManagerSidebarItem {
                            key: "{group.stage.id}",
                            label: translate_humanized(&group.stage.name),
                            count: group.sessions.len(),
                            selected: selected.as_ref() == Some(&group.stage.id),
                            dot: StageVisual::for_id(&group.stage.id).dot.to_string(),
                            onclick: move |_| onselect.call(Some(group.stage.id.clone())),
                        }
                    }
                }
                if archived_count > 0 {
                    ManagerSidebarItem {
                        label: translate("common-archived"),
                        count: archived_count,
                        selected: archived,
                        icon: Some(LineIcon::Archive),
                        onclick: move |_| onarchived.call(()),
                    }
                }
            }
        }
    }
}

#[component]
fn SessionFilterMenu(
    groups: Vec<StageGroup>,
    agents: Vec<(String, usize)>,
    projects: Vec<(String, usize)>,
    needle: String,
    step: SessionFilterStep,
    value: String,
    onstep: EventHandler<SessionFilterStep>,
    onvalue: EventHandler<String>,
    onselect: EventHandler<SessionFilter>,
) -> Element {
    match step {
        SessionFilterStep::Field => rsx! { SessionFilterFields { needle, onstep } },
        SessionFilterStep::Status => {
            rsx! { SessionStatusFilters { groups, needle, onstep, onselect } }
        }
        SessionFilterStep::Agent => rsx! {
            SessionValueFilters {
                title: translate("resume-column-agent"),
                kind: SessionFilterValueKind::Agent,
                values: agents,
                needle,
                onstep,
                onselect,
            }
        },
        SessionFilterStep::Project => rsx! {
            SessionValueFilters {
                title: translate("resume-column-project"),
                kind: SessionFilterValueKind::Project,
                values: projects,
                needle,
                onstep,
                onselect,
            }
        },
        SessionFilterStep::Updated => rsx! { SessionUpdatedFilters { onstep } },
        SessionFilterStep::Date(comparison) => {
            let candidate = UpdatedFilter::from_date(comparison, &value);
            rsx! {
                SessionUpdatedFilterInput {
                    title: format!("{} · {}", translate("common-updated"), comparison.label()),
                    input_type: "date".to_string(),
                    value,
                    candidate,
                    onstep,
                    onvalue,
                    onselect,
                }
            }
        }
        SessionFilterStep::Within => {
            let candidate = value.parse().ok().and_then(UpdatedFilter::within);
            rsx! {
                SessionUpdatedFilterInput {
                    title: format!("{} · {}", translate("common-updated"), UpdatedComparison::Within.label()),
                    input_type: "number".to_string(),
                    suffix: translate("common-days"),
                    value,
                    candidate,
                    onstep,
                    onvalue,
                    onselect,
                }
            }
        }
    }
}

#[component]
fn SessionFilterFields(needle: String, onstep: EventHandler<SessionFilterStep>) -> Element {
    let options = [
        ("common-status", SessionFilterStep::Status),
        ("resume-column-agent", SessionFilterStep::Agent),
        ("resume-column-project", SessionFilterStep::Project),
        ("common-updated", SessionFilterStep::Updated),
    ];
    rsx! {
        FilterMenu { title: translate("common-filter"),
            for (label_id, step) in options {
                if needle.is_empty() || translate(label_id).to_ascii_lowercase().contains(&needle) {
                    FilterOption {
                        key: "field-{label_id}",
                        label: translate(label_id),
                        prefix: "#".to_string(),
                        next: true,
                        onclick: move |_| onstep.call(step),
                    }
                }
            }
        }
    }
}

#[component]
fn SessionStatusFilters(
    groups: Vec<StageGroup>,
    needle: String,
    onstep: EventHandler<SessionFilterStep>,
    onselect: EventHandler<SessionFilter>,
) -> Element {
    rsx! {
        FilterMenu { title: translate("common-status"), onback: move |_| onstep.call(SessionFilterStep::Field),
            for group in groups {
                if needle.is_empty() || translate_humanized(&group.stage.name).to_ascii_lowercase().contains(&needle) {
                    FilterOption {
                        key: "filter-{group.stage.id}",
                        label: translate_humanized(&group.stage.name),
                        dot: StageVisual::for_id(&group.stage.id).dot.to_string(),
                        trailing: group.sessions.len().to_string(),
                        onclick: move |_| onselect.call(SessionFilter::Stage(group.stage.id.clone())),
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SessionFilterValueKind {
    Agent,
    Project,
}

impl SessionFilterValueKind {
    fn filter(self, value: String) -> SessionFilter {
        match self {
            Self::Agent => SessionFilter::Agent(value),
            Self::Project => SessionFilter::Project(value),
        }
    }
}

#[component]
fn SessionValueFilters(
    title: String,
    kind: SessionFilterValueKind,
    values: Vec<(String, usize)>,
    needle: String,
    onstep: EventHandler<SessionFilterStep>,
    onselect: EventHandler<SessionFilter>,
) -> Element {
    rsx! {
        FilterMenu { title, onback: move |_| onstep.call(SessionFilterStep::Field),
            for (value, count) in values {
                if needle.is_empty() || value.to_ascii_lowercase().contains(&needle) {
                    FilterOption {
                        key: "value-{value}",
                        label: value.clone(),
                        trailing: count.to_string(),
                        onclick: move |_| onselect.call(kind.filter(value.clone())),
                    }
                }
            }
        }
    }
}

#[component]
fn SessionUpdatedFilters(onstep: EventHandler<SessionFilterStep>) -> Element {
    rsx! {
        FilterMenu { title: translate("common-updated"), onback: move |_| onstep.call(SessionFilterStep::Field),
            for comparison in [UpdatedComparison::Before, UpdatedComparison::OnOrBefore, UpdatedComparison::After, UpdatedComparison::OnOrAfter] {
                FilterOption {
                    key: "updated-{comparison:?}",
                    label: comparison.label(),
                    detail: comparison.detail(),
                    next: true,
                    onclick: move |_| onstep.call(SessionFilterStep::Date(comparison)),
                }
            }
            FilterOption {
                label: UpdatedComparison::Within.label(),
                next: true,
                onclick: move |_| onstep.call(SessionFilterStep::Within),
            }
        }
    }
}

#[component]
fn SessionUpdatedFilterInput(
    title: String,
    input_type: String,
    #[props(default)] suffix: String,
    value: String,
    candidate: Option<UpdatedFilter>,
    onstep: EventHandler<SessionFilterStep>,
    onvalue: EventHandler<String>,
    onselect: EventHandler<SessionFilter>,
) -> Element {
    rsx! {
        FilterMenu { title, onback: move |_| onstep.call(SessionFilterStep::Updated),
            div { class: "flex items-center gap-2 p-1",
                div { class: "flex h-8 min-w-0 flex-1 items-center rounded-md bg-foreground/[0.035] ring-1 ring-inset ring-foreground/[0.09] focus-within:ring-foreground/[0.18]",
                    input {
                        r#type: input_type,
                        min: "1",
                        class: "h-full min-w-0 flex-1 bg-transparent px-2 text-[11px] text-foreground outline-none",
                        value,
                        oninput: move |event| onvalue.call(event.value()),
                    }
                    if !suffix.is_empty() {
                        span { class: "shrink-0 pr-2 text-[10px] text-muted-foreground", "{suffix}" }
                    }
                }
                button {
                    r#type: "button",
                    class: "vmux-primary-action h-8 shrink-0 rounded-md px-3 text-[11px] font-medium disabled:cursor-default disabled:opacity-35",
                    disabled: candidate.is_none(),
                    onclick: move |_| {
                        if let Some(updated) = candidate.clone() {
                            onselect.call(SessionFilter::Updated(updated));
                        }
                    },
                    {translate("common-apply")}
                }
            }
        }
    }
}

#[component]
pub(super) fn SessionsSkeleton() -> Element {
    rsx! {
        div { class: "min-w-[44rem] shrink-0 p-3", aria_busy: true, "data-vmux-loading-surface": "",
            div { class: "flex h-8 items-center gap-2", Skeleton { class: "h-3 w-24" } }
            for row in 0..10 {
                div { key: "{row}", class: "flex h-11 items-center gap-2.5 px-2",
                    Skeleton { class: "size-4 shrink-0 rounded-full" }
                    Skeleton { class: "h-3 w-10 shrink-0" }
                    div { class: "min-w-0 flex-1 space-y-1.5",
                        Skeleton { class: "h-3 w-1/2" }
                        Skeleton { class: "h-2 w-1/3" }
                    }
                    Skeleton { class: "h-4 w-20 shrink-0" }
                    Skeleton { class: "h-3 w-10 shrink-0" }
                }
            }
        }
    }
}
