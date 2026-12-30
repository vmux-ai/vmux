use std::rc::Rc;

use dioxus::prelude::*;
use vmux_ecs::UnixMillis;
use vmux_ecs::time::{CivilDate, LocalMidnightMillis};
use vmux_ui::components::empty_state::SkeletonRows;
use vmux_ui::components::filter::{FilterMenu, FilterOption};
use vmux_ui::components::manager::{
    ManagerFilterSearch, ManagerSidebarItem, ManagerSidebarSection,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{translate, translate_humanized};
use vmux_ui::icon::LineIcon;

use crate::event::{ManagerDateFilterAdded, ManagerFilterAdded, ManagerWithinFilterAdded};

use super::super::manager_controller::*;
use super::super::manager_model::*;

#[component]
pub(super) fn SessionSearch(
    controls: SessionControls,
    filter_picker: SessionFilterPicker,
    presentation: Rc<ManagerPresentation>,
) -> Element {
    let mut filter_step = filter_picker.filter_step;
    let mut filter_value = filter_picker.filter_value;
    rsx! {
        ManagerFilterSearch {
            value: controls.state.read().query.clone(),
            placeholder: translate("sessions-search"),
            filter_open: presentation.filter_requested,
            onsearch: move |query| controls.set_query.call(query),
            onkeydown: move |event: KeyboardEvent| {
                event.stop_propagation();
                if event.key() == Key::Backspace && controls.state.read().query.is_empty() {
                    let index = controls.state.read().filters.len().checked_sub(1);
                    if let Some(index) = index {
                        controls.remove_filter.call(index);
                    }
                }
                if event.key() == Key::Escape {
                    controls.set_query.call(String::new());
                }
            },
            on_filter_toggle: move |_| {
                let next = if controls.state.read().query.starts_with('#') {
                    String::new()
                } else {
                    "#".into()
                };
                controls.set_query.call(next);
                filter_step.set(SessionFilterStep::Field);
                filter_value.set(String::new());
            },
            on_filter_dismiss: move |_| controls.set_query.call(String::new()),
            SessionFilterMenu {
                groups: presentation.category_groups.clone(),
                agents: presentation.agent_options.clone(),
                projects: presentation.project_options.clone(),
                needle: presentation.filter_needle.clone(),
                step: filter_step(),
                value: filter_value(),
                onstep: move |step| {
                    filter_step.set(step);
                    filter_value.set(String::new());
                    controls.set_query.call("#".to_string());
                },
                onvalue: move |value| filter_value.set(value),
                onselect: move |filter| {
                    match filter {
                        SessionFilter::Updated(_) => match filter_step() {
                            SessionFilterStep::Date(comparison) => {
                                let _ = send(&ManagerDateFilterAdded {
                                    comparison,
                                    value: filter_value(),
                                });
                            }
                            SessionFilterStep::Within => {
                                if let Ok(days) = filter_value().parse() {
                                    let _ = send(&ManagerWithinFilterAdded { days });
                                }
                            }
                            _ => return,
                        },
                        filter => {
                            let _ = send(&ManagerFilterAdded { filter });
                        }
                    }
                    controls.set_query.call(String::new());
                    filter_step.set(SessionFilterStep::Field);
                    filter_value.set(String::new());
                },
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
                            dot: StageVisual::from(group.stage.id.as_str()).dot.to_string(),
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
            let candidate = value.parse::<CivilDate>().ok().and_then(|date| {
                let start = LocalMidnightMillis::try_from(date).ok()?.0;
                let next = LocalMidnightMillis::try_from((date + 1)?).ok()?.0;
                let threshold = match comparison {
                    UpdatedComparison::Before | UpdatedComparison::OnOrAfter => start,
                    UpdatedComparison::OnOrBefore | UpdatedComparison::After => next,
                    UpdatedComparison::Within => return None,
                };
                Some(UpdatedFilter {
                    comparison,
                    threshold,
                    value_label: value.clone(),
                })
            });
            rsx! {
                SessionUpdatedFilterInput {
                    title: format!("{} · {}", translate("common-updated"), String::from(crate::manager::UpdatedComparisonOps(comparison))),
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
            let candidate = value
                .parse::<u64>()
                .ok()
                .filter(|days| *days > 0)
                .and_then(|days| i64::try_from(days).ok())
                .and_then(|days| {
                    let millis = days.checked_mul(86_400_000)?;
                    Some(UpdatedFilter {
                        comparison: UpdatedComparison::Within,
                        threshold: UnixMillis::now().0.checked_sub(millis)?,
                        value_label: days.to_string(),
                    })
                });
            rsx! {
                SessionUpdatedFilterInput {
                    title: format!("{} · {}", translate("common-updated"), String::from(crate::manager::UpdatedComparisonOps(UpdatedComparison::Within))),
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
                        dot: StageVisual::from(group.stage.id.as_str()).dot.to_string(),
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
                        onclick: move |_| {
                            let filter = match kind {
                                SessionFilterValueKind::Agent => SessionFilter::Agent(value.clone()),
                                SessionFilterValueKind::Project => {
                                    SessionFilter::Project(value.clone())
                                }
                            };
                            onselect.call(filter);
                        },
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
                    label: String::from(crate::manager::UpdatedComparisonOps(comparison)),
                    detail: match comparison {
                        UpdatedComparison::Before => "<",
                        UpdatedComparison::OnOrBefore => "≤",
                        UpdatedComparison::After => ">",
                        UpdatedComparison::OnOrAfter => "≥",
                        UpdatedComparison::Within => "",
                    }
                    .to_string(),
                    next: true,
                    onclick: move |_| onstep.call(SessionFilterStep::Date(comparison)),
                }
            }
            FilterOption {
                label: String::from(crate::manager::UpdatedComparisonOps(UpdatedComparison::Within)),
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
                        onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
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
        SkeletonRows {
            count: 10,
            row_height: 44,
            show_avatar: true,
            show_trailing: true,
            class: "min-w-[44rem] shrink-0 p-3".to_string(),
        }
    }
}
