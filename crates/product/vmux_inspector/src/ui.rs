pub use callbacks::Callbacks;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{ConnectionStatus, EcsSection, InspectorView};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::manager::{
    ManagerPage, ManagerSearch, ManagerSearchRow, ManagerSidebarItem,
};
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page::PageContent;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::hooks::use_theme;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::{RouteView, Snapshot};
use plugins::PluginsView;
use snapshots::SnapshotsView;
use timeline::TimelineView;
use world::WorldView;

mod callbacks;
mod entity_matrix;
mod mutation_modal;
mod plugin_graph;
mod plugins;
mod snapshots;
mod structured_payload;
mod timeline;
mod trace_stream;
mod world;

#[component]
pub fn Page(
    state: Snapshot,
    #[props(default)] header_prefix: Option<Element>,
    #[props(default)] callbacks: Callbacks,
) -> Element {
    use_theme();
    let search_value = state.search.clone();
    let comp_filter = state.component_filter.clone();
    let owner_filter = state.plugin_owner.clone();

    let active_rt = state
        .runtimes
        .iter()
        .find(|rt| rt.id == state.active_runtime)
        .or_else(|| state.runtimes.first());
    let runtime_label = active_rt
        .map(|rt| format!("{} ({})", rt.label, rt.target_profile))
        .unwrap_or_else(|| translate("inspector-runtime-local"));
    let runtime_status = active_rt.map(|rt| {
        translate(match rt.status {
            ConnectionStatus::Connected => "inspector-status-live",
            ConnectionStatus::Disconnected => "inspector-status-offline",
            ConnectionStatus::OfflineSnapshot => "inspector-status-postmortem",
        })
    });
    let runtime_rev = active_rt.map(|rt| format!("v{}", rt.sdk_revision));

    let active_tab = <&'static str>::from(RouteView(state.view)).to_string();

    let tabs = vec![
        SegmentedControlItem {
            id: "plugins".into(),
            label: translate("inspector-tab-plugins"),
            icon: None,
        },
        SegmentedControlItem {
            id: "ecs".into(),
            label: translate("inspector-tab-ecs"),
            icon: None,
        },
        SegmentedControlItem {
            id: "timeline".into(),
            label: translate("inspector-tab-timeline"),
            icon: None,
        },
        SegmentedControlItem {
            id: "snapshots".into(),
            label: translate("inspector-tab-snapshots"),
            icon: None,
        },
    ];

    let on_select_runtime = callbacks.on_select_runtime;
    let on_mutation_unlock_header = callbacks.on_mutation_unlock;
    let on_select_view_header = callbacks.on_select_view;
    let on_refresh = callbacks.on_refresh;
    let on_snapshot_capture = callbacks.on_snapshot_capture;
    let on_toggle_sidebar = callbacks.on_toggle_sidebar;
    let on_filter = callbacks.on_filter;
    let on_mutation_unlock_banner = callbacks.on_mutation_unlock;

    let header_bar = rsx! {
        div { class: "flex flex-wrap items-center justify-between gap-1.5 px-3 py-2",
            div { class: "flex flex-wrap items-center gap-1.5",
                if state.runtimes.len() > 1 {
                    SegmentedControl {
                        active: state.active_runtime.clone(),
                        items: state
                            .runtimes
                            .iter()
                            .map(|rt| {
                                let label = if rt.label.eq_ignore_ascii_case(&rt.target_profile) {
                                    rt.label.clone()
                                } else {
                                    format!("{} ({})", rt.label, rt.target_profile)
                                };
                                SegmentedControlItem {
                                    id: rt.id.clone(),
                                    label,
                                    icon: None,
                                }
                            })
                            .collect(),
                        onselect: move |runtime_id: String| {
                            on_select_runtime.call(runtime_id);
                        },
                    }
                } else {
                    Badge { class: "rounded-md bg-foreground/[0.06] px-2 py-1 font-mono text-[11px] text-foreground",
                        "{runtime_label}"
                    }
                }
                if let Some(status) = runtime_status {
                    Badge { class: "rounded-md bg-foreground/[0.04] px-2 py-1 font-mono text-[10px] text-muted-foreground",
                        {match runtime_rev {
                            Some(rev) => format!("{status} · {rev}"),
                            None => status,
                        }}
                    }
                } else if let Some(rev) = runtime_rev {
                    Badge { class: "rounded-md bg-foreground/[0.04] px-2 py-1 font-mono text-[10px] text-muted-foreground",
                        "{rev}"
                    }
                }
                if state.mutation_build_enabled {
                    {
                        let unlocked = state.mutation_unlocked;
                        rsx! {
                            Button {
                                variant: if unlocked { ButtonVariant::Destructive } else { ButtonVariant::Secondary },
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    on_mutation_unlock_header.call(!unlocked);
                                },
                                {translate(if unlocked {
                                    "inspector-mutation-lock"
                                } else {
                                    "inspector-mutation-unlock"
                                })}
                            }
                        }
                    }
                } else {
                    Badge { class: "rounded-md bg-foreground/[0.04] px-2 py-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground",
                        {translate("inspector-read-only")}
                    }
                }
                SegmentedControl {
                    active: active_tab,
                    items: tabs,
                    onselect: move |id: String| {
                        let view = match id.as_str() {
                            "ecs" => InspectorView::Ecs,
                            "timeline" => InspectorView::Timeline,
                            "snapshots" => InspectorView::Snapshots,
                            _ => InspectorView::Plugins,
                        };
                        on_select_view_header.call(view);
                    },
                }
            }
            div { class: "flex items-center gap-1.5",
                button {
                    r#type: "button",
                    title: translate("common-refresh"),
                    aria_label: translate("common-refresh"),
                    class: "inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-card text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                    onclick: move |_| {
                        on_refresh.call(true);
                    },
                    LineIconView { icon: LineIcon::RefreshCw, class: "size-3".to_string() }
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |_| {
                        on_snapshot_capture.call(String::new());
                    },
                    {translate("inspector-capture-snapshot")}
                }
            }
        }
    };

    rsx! {
        document::Title { {translate("inspector-title")} }
        ManagerPage {
            if let Some(prefix) = header_prefix {
                {prefix}
            }
            MasterDetailShell {
                sidebar_width: 248,
                min_sidebar_width: 180,
                max_sidebar_width: 420,
                sidebar_open: !state.sidebar_collapsed,
                sidebar_label: translate("inspector-title"),
                detail_label: translate("inspector-title"),
                on_toggle_sidebar: move |open| {
                    on_toggle_sidebar.call(open);
                },
                header: Some(header_bar),
                sidebar: rsx! {
                    div { class: "flex flex-col gap-1 px-1.5 py-2",
                        ManagerSearchRow {
                            ManagerSearch {
                                value: search_value,
                                placeholder: translate("inspector-search"),
                                onsearch: move |query| {
                                    on_filter.call((
                                        query,
                                        comp_filter.clone(),
                                        owner_filter.clone(),
                                        0,
                                    ));
                                },
                            }
                        }
                        InspectorSidebar {
                            state: state.clone(),
                            callbacks: callbacks.clone(),
                        }
                    }
                },
                detail: rsx! {
                    PageContent { content_class: "@container/inspector mx-auto w-full max-w-7xl space-y-4",
                        if state.mutation_build_enabled && state.mutation_unlocked {
                            div {
                                role: "status",
                                class: "flex flex-wrap items-center justify-between gap-2 rounded-lg bg-warning/12 px-3 py-2 text-xs text-warning",
                                span { {translate("inspector-mutation-banner")} }
                                Button {
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Xs,
                                    onclick: move |_| {
                                        on_mutation_unlock_banner.call(false);
                                    },
                                    {translate("inspector-mutation-lock")}
                                }
                            }
                        }

                        if let Some(error) = &state.status_error {
                            div {
                                role: "alert",
                                class: "rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive",
                                "{error}"
                            }
                        }

                        match state.view {
                            InspectorView::Plugins => rsx! {
                                PluginsView { state: state.clone(), callbacks: callbacks.clone() }
                            },
                            InspectorView::Ecs => rsx! {
                                WorldView { state: state.clone(), callbacks: callbacks.clone() }
                            },
                            InspectorView::Snapshots => rsx! {
                                SnapshotsView { state: state.clone(), callbacks: callbacks.clone() }
                            },
                            InspectorView::Timeline => rsx! {
                                TimelineView { state: state.clone(), callbacks: callbacks.clone() }
                            },
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn InspectorSidebar(state: Snapshot, callbacks: Callbacks) -> Element {
    let query = state.search.to_ascii_lowercase();
    match state.view {
        InspectorView::Plugins => {
            let plugins: Vec<_> = state
                .graph
                .plugins
                .iter()
                .filter(|plugin| {
                    query.is_empty()
                        || plugin.name.to_ascii_lowercase().contains(&query)
                        || plugin.id.to_ascii_lowercase().contains(&query)
                        || plugin.crate_name.to_ascii_lowercase().contains(&query)
                })
                .cloned()
                .collect();
            let on_select_plugin = callbacks.on_select_plugin;
            rsx! {
                nav { class: "flex flex-col gap-1 pb-3",
                    p { class: "px-2 py-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate_with(
                            "inspector-plugins-count",
                            &[
                                ("enabled", TranslationValue::Number(i64::from(state.graph.installed_count))),
                                ("total", TranslationValue::Number(i64::from(state.graph.declared_count))),
                            ],
                        )}
                    }
                    {
                        let active_plugin = state
                            .selected_plugin
                            .clone()
                            .or_else(|| plugins.first().map(|plugin| plugin.id.clone()));
                        rsx! {
                            for plugin in plugins {
                                {
                                    let id = plugin.id.clone();
                                    let selected = active_plugin.as_deref() == Some(id.as_str());
                                    let count = plugin.dependencies.len();
                                    rsx! {
                                        ManagerSidebarItem {
                                            key: "{id}",
                                            label: plugin.name.clone(),
                                            count,
                                            show_count: count > 0,
                                            selected,
                                            onclick: move |_| {
                                                on_select_plugin.call(Some(id.clone()));
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        InspectorView::Ecs => {
            let sections = [
                (
                    EcsSection::Entities,
                    "inspector-section-entities",
                    state.world.summary.entity_count as usize,
                ),
                (
                    EcsSection::Resources,
                    "inspector-section-resources",
                    state.world.summary.resource_count as usize,
                ),
                (
                    EcsSection::Schedules,
                    "inspector-section-schedules",
                    state.world.summary.schedule_count as usize,
                ),
                (
                    EcsSection::Observers,
                    "inspector-section-observers",
                    state.world.summary.observer_count as usize,
                ),
            ];
            let current_search = state.search.clone();
            let current_owner = state.plugin_owner.clone();
            let active_comp = state.component_filter.clone();
            let on_select_section = callbacks.on_select_section;
            let on_filter = callbacks.on_filter;
            rsx! {
                nav { class: "flex flex-col gap-3 pb-3",
                    div { class: "flex flex-col gap-0.5",
                        for (section, label_key, count) in sections {
                            ManagerSidebarItem {
                                key: "{label_key}",
                                label: translate(label_key),
                                count,
                                show_count: true,
                                selected: state.section == section,
                                onclick: move |_| {
                                    on_select_section.call(section);
                                },
                            }
                        }
                    }
                    if !state.world.summary.top_components.is_empty() {
                        div { class: "flex flex-col gap-0.5",
                            p { class: "px-2 py-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                                {translate("inspector-top-components")}
                            }
                            if !active_comp.is_empty()
                                && !state
                                    .world
                                    .summary
                                    .top_components
                                    .iter()
                                    .take(20)
                                    .any(|comp| comp.short_name.eq_ignore_ascii_case(&active_comp))
                            {
                                {
                                    let search = current_search.clone();
                                    let owner = current_owner.clone();
                                    let label = active_comp.clone();
                                    rsx! {
                                        ManagerSidebarItem {
                                            key: "active-filter-{label}",
                                            label,
                                            count: state.world.total_matching as usize,
                                            show_count: true,
                                            selected: true,
                                            onclick: move |_| {
                                                on_filter.call((
                                                    search.clone(),
                                                    String::new(),
                                                    owner.clone(),
                                                    0,
                                                ));
                                            },
                                        }
                                    }
                                }
                            }
                            for comp in state.world.summary.top_components.iter().take(20).cloned() {
                                {
                                    let comp_name = comp.short_name.clone();
                                    let selected = active_comp.eq_ignore_ascii_case(&comp_name);
                                    let search = current_search.clone();
                                    let owner = current_owner.clone();
                                    rsx! {
                                        ManagerSidebarItem {
                                            key: "{comp.id}",
                                            label: comp_name.clone(),
                                            count: comp.entity_count as usize,
                                            show_count: true,
                                            selected,
                                            onclick: move |_| {
                                                let next = if selected {
                                                    String::new()
                                                } else {
                                                    comp_name.clone()
                                                };
                                                on_filter.call((
                                                    search.clone(),
                                                    next,
                                                    owner.clone(),
                                                    0,
                                                ));
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        InspectorView::Snapshots | InspectorView::Timeline => {
            let on_select_view = callbacks.on_select_view;
            rsx! {
                nav { class: "flex flex-col gap-1 pb-3",
                    p { class: "px-2 py-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("inspector-snapshots-retained")}
                    }
                    for snap in state.snapshots.iter().cloned() {
                        ManagerSidebarItem {
                            key: "{snap.id}",
                            label: snap.label.clone(),
                            count: snap.entity_count as usize,
                            show_count: true,
                            selected: state.compare_before.as_deref() == Some(snap.id.as_str()),
                            onclick: move |_| {
                                on_select_view.call(InspectorView::Snapshots);
                            },
                        }
                    }
                }
            }
        }
    }
}
