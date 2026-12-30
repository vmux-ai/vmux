use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{AgentPromptKind, InspectorView, PluginDescriptorRow};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::plugin_graph::PluginNodeGraph;
use crate::{
    InspectorAgentActionRequest, InspectorFilterRequest, InspectorOpenSourceRequest,
    InspectorSelectPluginRequest, InspectorSelectViewRequest, InspectorUiState,
};

#[component]
pub(super) fn PluginsView(state: InspectorUiState) -> Element {
    let query = state.search.to_ascii_lowercase();
    let plugins: Vec<PluginDescriptorRow> = state
        .graph
        .plugins
        .iter()
        .filter(|plugin| {
            query.is_empty()
                || plugin.name.to_ascii_lowercase().contains(&query)
                || plugin.id.to_ascii_lowercase().contains(&query)
                || plugin.crate_name.to_ascii_lowercase().contains(&query)
                || plugin.type_name.to_ascii_lowercase().contains(&query)
        })
        .cloned()
        .collect();

    let selected = state
        .selected_plugin
        .as_deref()
        .and_then(|id| state.graph.plugins.iter().find(|plugin| plugin.id == id))
        .or_else(|| plugins.first())
        .cloned();

    rsx! {
        div { class: "grid items-start gap-4 @3xl/inspector:grid-cols-[minmax(0,1fr)_20.5rem]",
            section { class: "min-w-0 space-y-3",
                div { class: "flex flex-wrap items-center gap-2 rounded-xl bg-foreground/[0.025] px-4 py-3 text-xs",
                    span { class: "font-medium text-foreground",
                        {translate("inspector-composition-profile")}
                    }
                    Badge { class: "rounded bg-foreground/[0.06] px-2 py-0.5 font-mono text-[11px]",
                        "{state.graph.profile.target}"
                    }
                    span { class: "text-muted-foreground",
                        "{state.graph.installed_count}/{state.graph.declared_count}"
                    }
                }
                if plugins.is_empty() {
                    div { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
                        {translate("common-no-results")}
                    }
                } else {
                    PluginNodeGraph {
                        plugins,
                        selected_id: selected.as_ref().map(|cur| cur.id.clone()),
                    }
                }
            }
            if let Some(plugin) = selected {
                {
                    let mut dependents: Vec<String> = state
                        .graph
                        .plugins
                        .iter()
                        .filter(|other| {
                            other.id != plugin.id
                                && other.dependencies.iter().any(|dep| dep == &plugin.id)
                        })
                        .map(|other| other.id.clone())
                        .collect();
                    dependents.sort();
                    rsx! {
                        aside { class: "min-w-0 @3xl/inspector:sticky @3xl/inspector:top-0",
                            PluginDetailPanel { plugin, dependents }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PluginDetailPanel(plugin: PluginDescriptorRow, dependents: Vec<String>) -> Element {
    let source_file = plugin.source_file.clone();
    let source_line = plugin.source_line;
    let crate_name = plugin.crate_name.clone();
    let explain_label = plugin.name.clone();
    let diagnose_label = plugin.name.clone();
    let modify_label = plugin.name.clone();

    rsx! {
        div { class: "space-y-4 rounded-xl bg-foreground/[0.025] p-4 text-xs",
            header { class: "space-y-1",
                h2 { class: "text-sm font-semibold text-foreground", "{plugin.name}" }
                p { class: "break-all font-mono text-[10px] text-muted-foreground",
                    "{plugin.type_name}"
                }
            }
            div { class: "space-y-1.5",
                div { class: "flex flex-wrap gap-1.5",
                    if !source_file.is_empty() {
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let _ = send(&InspectorOpenSourceRequest {
                                    file: source_file.clone(),
                                    line: Some(source_line),
                                });
                            },
                            {translate("inspector-open-source")}
                        }
                    }
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorFilterRequest {
                                search: String::new(),
                                component_filter: String::new(),
                                plugin_owner: crate_name.clone(),
                                offset: 0,
                            });
                            let _ = send(&InspectorSelectViewRequest {
                                view: InspectorView::Ecs,
                            });
                        },
                        {translate("inspector-view-in-ecs")}
                    }
                }
                div { class: "flex flex-wrap gap-1.5",
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorAgentActionRequest {
                                kind: AgentPromptKind::Explain,
                                target_label: explain_label.clone(),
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
                                target_label: diagnose_label.clone(),
                            });
                        },
                        {translate("inspector-agent-diagnose")}
                    }
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorAgentActionRequest {
                                kind: AgentPromptKind::ModifyPlugin,
                                target_label: modify_label.clone(),
                            });
                        },
                        {translate("inspector-agent-modify-plugin")}
                    }
                }
            }
            PluginDependencyList {
                title: translate("inspector-dependencies"),
                items: plugin.dependencies.clone(),
            }
            PluginDependencyList {
                title: translate("inspector-dependents"),
                items: dependents,
            }
            PluginMetaList {
                title: translate("inspector-pages"),
                items: plugin.pages.clone(),
            }
            PluginMetaList {
                title: translate("inspector-tools"),
                items: plugin.tools.clone(),
            }
            PluginMetaList {
                title: translate("inspector-targets"),
                items: plugin.targets.clone(),
            }
            if !plugin.source_file.is_empty() {
                div { class: "space-y-1",
                    p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("inspector-source-location")}
                    }
                    p { class: "break-all font-mono text-[10px] text-muted-foreground",
                        "{plugin.source_file}:{plugin.source_line}"
                    }
                }
            }
        }
    }
}

#[component]
fn PluginDependencyList(title: String, items: Vec<String>) -> Element {
    if items.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "space-y-1.5",
            p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                "{title}"
            }
            div { class: "flex flex-wrap gap-1",
                for item in items {
                    {
                        let target = item.clone();
                        rsx! {
                            button {
                                key: "{item}",
                                r#type: "button",
                                class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-foreground transition-colors hover:bg-foreground/[0.12]",
                                onclick: move |_| {
                                    let _ = send(&InspectorSelectPluginRequest {
                                        plugin_id: Some(target.clone()),
                                    });
                                },
                                "{item}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PluginMetaList(title: String, items: Vec<String>) -> Element {
    if items.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "space-y-1.5",
            p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                "{title}"
            }
            div { class: "flex flex-wrap gap-1",
                for item in items {
                    Badge { class: "rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[10px] text-foreground",
                        "{item}"
                    }
                }
            }
        }
    }
}
