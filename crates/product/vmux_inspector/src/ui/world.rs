use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{
    AgentPromptKind, ComponentValueRow, ConnectionStatus, EcsSection, EntityDetail, ResourceDetail,
    RuntimeKind,
};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::entity_matrix::EntityMatrixTable;
use super::mutation_modal::{ComponentMutationControls, MutationHistoryPanel};
use super::structured_payload::StructuredPayloadView;
use crate::{
    InspectorAgentActionRequest, InspectorFilterRequest, InspectorOpenSourceRequest,
    InspectorSelectEntityRequest, InspectorSelectResourceRequest, InspectorUiState,
};

#[component]
pub(super) fn WorldView(state: InspectorUiState) -> Element {
    let summary = &state.world.summary;
    let active_is_local = state
        .runtimes
        .iter()
        .find(|rt| rt.id == state.active_runtime)
        .is_none_or(|rt| {
            rt.kind == RuntimeKind::Desktop && rt.status == ConnectionStatus::Connected
        });
    rsx! {
        div { class: "space-y-4",
            div { class: "grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6",
                StatTile { label: translate("inspector-section-entities"), value: summary.entity_count.to_string() }
                StatTile { label: translate("inspector-archetypes"), value: summary.archetype_count.to_string() }
                StatTile { label: translate("inspector-components"), value: summary.component_type_count.to_string() }
                StatTile { label: translate("inspector-section-resources"), value: summary.resource_count.to_string() }
                StatTile { label: translate("inspector-section-schedules"), value: summary.schedule_count.to_string() }
                StatTile { label: translate("inspector-section-observers"), value: summary.observer_count.to_string() }
            }
            div { class: "grid items-start gap-4 @3xl/inspector:grid-cols-[minmax(0,1fr)_24rem]",
                section { class: "min-w-0 space-y-2",
                    match state.section {
                        EcsSection::Entities => rsx! { EntitiesList { state: state.clone() } },
                        EcsSection::Resources => rsx! { ResourcesList { state: state.clone() } },
                        EcsSection::Schedules => rsx! { SchedulesList { state: state.clone() } },
                        EcsSection::Observers => rsx! { ObserversList { state: state.clone() } },
                    }
                }
                aside { class: "min-w-0 space-y-3 @3xl/inspector:sticky @3xl/inspector:top-0",
                    if let Some(detail) = &state.entity_detail {
                        EntityDetailPanel {
                            detail: detail.clone(),
                            runtime_label: state.active_runtime.clone(),
                            mutation_unlocked: state.mutation_build_enabled
                                && state.mutation_unlocked
                                && active_is_local,
                        }
                    } else if let Some(detail) = &state.resource_detail {
                        ResourceDetailPanel { detail: detail.clone() }
                    } else {
                        div { class: "rounded-xl bg-foreground/[0.025] p-5 text-xs text-muted-foreground",
                            {translate("inspector-select-prompt")}
                        }
                    }
                    if state.mutation_build_enabled && active_is_local && !state.mutations.is_empty() {
                        MutationHistoryPanel { mutations: state.mutations.clone() }
                    }
                }
            }
        }
    }
}

#[component]
fn StatTile(label: String, value: String) -> Element {
    rsx! {
        div { class: "rounded-xl bg-foreground/[0.025] px-3 py-2",
            p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70", "{label}" }
            p { class: "mt-0.5 font-mono text-sm font-semibold tabular-nums text-foreground", "{value}" }
        }
    }
}

#[component]
fn EntitiesList(state: InspectorUiState) -> Element {
    let total = state.world.total_matching;
    let offset = state.world.offset;
    let limit = state.world.limit.max(1);
    let has_prev = offset > 0;
    let has_next = u64::from(offset).saturating_add(u64::from(limit)) < total;
    let search_prev = state.search.clone();
    let comp_prev = state.component_filter.clone();
    let owner_prev = state.plugin_owner.clone();
    let search_next = state.search.clone();
    let comp_next = state.component_filter.clone();
    let owner_next = state.plugin_owner.clone();

    rsx! {
        div { class: "space-y-2",
            if state.world.entities.is_empty() {
                div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
                    {translate("common-no-results")}
                }
            } else {
                EntityMatrixTable {
                    entities: state.world.entities.clone(),
                    selected_entity: state.selected_entity,
                    search: state.search.clone(),
                    component_filter: state.component_filter.clone(),
                    plugin_owner: state.plugin_owner.clone(),
                    has_more: has_next && limit < 250,
                    loading_more: state.entities_loading_more,
                }
            }
            if has_prev || has_next {
                div { class: "flex items-center justify-between pt-2 text-xs text-muted-foreground",
                    span { class: "font-mono text-[11px] tabular-nums",
                        if state.world.entities.is_empty() {
                            "0 / {total}"
                        } else {
                            "{offset + 1}-{u64::from(offset + state.world.entities.len() as u32)} / {total}"
                        }
                    }
                    div { class: "flex gap-1.5",
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            disabled: !has_prev,
                            onclick: move |_| {
                                let _ = send(&InspectorFilterRequest {
                                    search: search_prev.clone(),
                                    component_filter: comp_prev.clone(),
                                    plugin_owner: owner_prev.clone(),
                                    offset: offset.saturating_sub(limit),
                                });
                            },
                            {translate("inspector-prev-page")}
                        }
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            disabled: !has_next,
                            onclick: move |_| {
                                let _ = send(&InspectorFilterRequest {
                                    search: search_next.clone(),
                                    component_filter: comp_next.clone(),
                                    plugin_owner: owner_next.clone(),
                                    offset: offset.saturating_add(limit),
                                });
                            },
                            {translate("inspector-next-page")}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ResourcesList(state: InspectorUiState) -> Element {
    let resources = state.world.resources;
    let selected_resource = state.selected_resource;
    let item_count = resources.len();
    let pinned_indices = selected_resource
        .as_deref()
        .and_then(|name| resources.iter().position(|res| res.name == name))
        .into_iter()
        .collect::<Vec<_>>();
    let empty = rsx! {
        div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
            {translate("common-no-results")}
        }
    };

    rsx! {
        VirtualList {
            item_count,
            item_height: 36.0,
            viewport_height: 480.0,
            overscan: 6,
            pinned_indices,
            scroll_align: VirtualScrollAlign::Auto,
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            empty: Some(empty),
            class: "rounded-xl bg-foreground/[0.02]",
            render_row: move |vrow: VirtualListRow| {
                let Some(res) = resources.get(vrow.index) else {
                    return rsx! {};
                };
                let name = res.name.clone();
                let selected = selected_resource.as_deref() == Some(name.as_str());
                let class = if selected {
                    "flex h-9 w-full cursor-pointer items-center justify-between gap-2 border-b border-border/40 bg-foreground/[0.08] px-3 text-left transition-colors"
                } else {
                    "flex h-9 w-full cursor-pointer items-center justify-between gap-2 border-b border-border/40 px-3 text-left transition-colors hover:bg-foreground/[0.05]"
                };
                rsx! {
                    button {
                        r#type: "button",
                        class: "{class}",
                        onclick: move |_| {
                            let _ = send(&InspectorSelectResourceRequest {
                                resource_name: Some(name.clone()),
                            });
                        },
                        span { class: "truncate text-xs font-medium text-foreground", "{res.short_name}" }
                        div { class: "flex shrink-0 items-center gap-1.5",
                            if res.redacted {
                                Badge { class: "rounded bg-destructive/15 px-1.5 py-0.5 font-mono text-[9px] text-destructive",
                                    {translate("inspector-redacted")}
                                }
                            } else if !res.reflected {
                                Badge { class: "rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[9px] text-muted-foreground",
                                    {translate("inspector-opaque")}
                                }
                            }
                            span { class: "font-mono text-[10px] tabular-nums text-muted-foreground",
                                "{res.size_bytes}B"
                            }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn SchedulesList(state: InspectorUiState) -> Element {
    rsx! {
        div { class: "space-y-2",
            for schedule in state.world.schedules.iter().cloned() {
                details {
                    key: "{schedule.label}",
                    class: "rounded-xl bg-foreground/[0.025] px-3 py-2 text-xs",
                    summary { class: "flex cursor-pointer items-center justify-between font-medium text-foreground",
                        span { "{schedule.label}" }
                        span { class: "font-mono text-[10px] tabular-nums text-muted-foreground",
                            "{schedule.system_count}"
                        }
                    }
                    div { class: "mt-2 space-y-1 pl-2",
                        for sys in schedule.systems {
                            p { class: "truncate font-mono text-[10px] text-muted-foreground", "{sys}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ObserversList(state: InspectorUiState) -> Element {
    let observers = state.world.observers;
    let item_count = observers.len();
    let empty = rsx! {
        div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
            {translate("common-no-results")}
        }
    };

    rsx! {
        VirtualList {
            item_count,
            item_height: 36.0,
            viewport_height: 480.0,
            overscan: 6,
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            empty: Some(empty),
            class: "rounded-xl bg-foreground/[0.02]",
            render_row: move |vrow: VirtualListRow| {
                let Some(obs) = observers.get(vrow.index) else {
                    return rsx! {};
                };
                let watch_target = obs.watch_target;
                rsx! {
                    div { class: "flex h-9 items-center justify-between gap-2 border-b border-border/40 px-3 text-xs",
                        span { class: "truncate font-mono text-[11px] text-foreground", "{obs.name}" }
                        if let Some(target) = watch_target {
                            Button {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    let _ = send(&InspectorSelectEntityRequest {
                                        entity: Some(target),
                                    });
                                },
                                "#{target}"
                            }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn EntityDetailPanel(
    detail: EntityDetail,
    runtime_label: String,
    mutation_unlocked: bool,
) -> Element {
    let source = detail.source_file.clone();
    let explain_name = detail.name.clone();
    let diagnose_name = detail.name.clone();
    let entity_bits = detail.entity;
    let entity_name = detail.name.clone();
    let mut components = detail.components;
    components.sort_by(|a, b| {
        b.reflected
            .cmp(&a.reflected)
            .then_with(|| a.short_name.cmp(&b.short_name))
    });
    rsx! {
        div { class: "space-y-3 rounded-xl bg-foreground/[0.025] p-4 text-xs",
            header { class: "space-y-1",
                h2 { class: "text-sm font-semibold text-foreground", "{detail.name}" }
                p { class: "font-mono text-[10px] text-muted-foreground", "bits: {detail.entity}" }
            }
            div { class: "flex flex-wrap gap-1.5",
                if let Some(file) = source {
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorOpenSourceRequest {
                                file: file.clone(),
                                line: Some(1),
                            });
                        },
                        {translate("inspector-open-source")}
                    }
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorAgentActionRequest {
                            kind: AgentPromptKind::Explain,
                            target_label: explain_name.clone(),
                        });
                    },
                    {translate("inspector-agent-explain")}
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorAgentActionRequest {
                            kind: AgentPromptKind::Diagnose,
                            target_label: diagnose_name.clone(),
                        });
                    },
                    {translate("inspector-agent-diagnose")}
                }
            }
            div { class: "space-y-1.5",
                for comp in components {
                    ComponentCard {
                        key: "{entity_bits}-{comp.id}",
                        comp,
                        runtime_label: runtime_label.clone(),
                        entity_bits,
                        entity_name: entity_name.clone(),
                        mutation_unlocked,
                    }
                }
            }
            if !detail.relationships.is_empty() {
                div { class: "space-y-1",
                    p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("inspector-relationships")}
                    }
                    div { class: "flex flex-wrap gap-1",
                        for link in detail.relationships.iter().cloned() {
                            Button {
                                key: "{link.relation}-{link.target}",
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    let _ = send(&InspectorSelectEntityRequest {
                                        entity: Some(link.target),
                                    });
                                },
                                "{link.relation}: {link.target_name}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ComponentCard(
    comp: ComponentValueRow,
    runtime_label: String,
    entity_bits: u64,
    entity_name: String,
    mutation_unlocked: bool,
) -> Element {
    rsx! {
        details { class: "rounded-lg bg-foreground/[0.03] px-3 py-2", open: comp.reflected,
            summary { class: "flex cursor-pointer items-center justify-between gap-2",
                span { class: "truncate font-mono text-[11px] font-medium text-foreground",
                    "{comp.short_name}"
                }
                div { class: "flex shrink-0 items-center gap-1",
                    if comp.redacted {
                        Badge { class: "rounded bg-destructive/15 px-1.5 py-0.5 font-mono text-[9px] text-destructive",
                            {translate("inspector-redacted")}
                        }
                    } else if !comp.reflected {
                        Badge { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[9px] text-muted-foreground",
                            {translate("inspector-opaque")}
                        }
                    }
                    span { class: "font-mono text-[9px] text-muted-foreground",
                        "{comp.storage} · {comp.size_bytes}B · t{comp.changed_tick}"
                    }
                }
            }
            if !comp.value_json.is_empty() {
                div { class: "mt-2",
                    StructuredPayloadView {
                        json: comp.value_json.clone(),
                        root_label: comp.short_name.clone(),
                        default_expanded_depth: 1,
                        max_height_class: "max-h-60".to_string(),
                    }
                }
            }
            if mutation_unlocked {
                ComponentMutationControls {
                    runtime_label,
                    entity_bits,
                    entity_name,
                    comp: comp.clone(),
                }
            }
        }
    }
}

#[component]
fn ResourceDetailPanel(detail: ResourceDetail) -> Element {
    let source = detail.source_file.clone();
    let explain_name = detail.short_name.clone();
    rsx! {
        div { class: "space-y-3 rounded-xl bg-foreground/[0.025] p-4 text-xs",
            header { class: "space-y-1",
                h2 { class: "text-sm font-semibold text-foreground", "{detail.short_name}" }
                p { class: "break-all font-mono text-[10px] text-muted-foreground", "{detail.name}" }
            }
            div { class: "flex flex-wrap gap-1.5",
                if let Some(file) = source {
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorOpenSourceRequest {
                                file: file.clone(),
                                line: Some(1),
                            });
                        },
                        {translate("inspector-open-source")}
                    }
                }
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        let _ = send(&InspectorAgentActionRequest {
                            kind: AgentPromptKind::Explain,
                            target_label: explain_name.clone(),
                        });
                    },
                    {translate("inspector-agent-explain")}
                }
            }
            if detail.value_json.is_empty() {
                p { class: "font-mono text-[11px] text-muted-foreground",
                    {translate("inspector-opaque")}
                }
            } else {
                StructuredPayloadView {
                    json: detail.value_json,
                    root_label: detail.short_name,
                    default_expanded_depth: 2,
                    max_height_class: "max-h-96".to_string(),
                }
            }
        }
    }
}
