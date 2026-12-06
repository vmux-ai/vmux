use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{AdapterRole, AgentPromptKind, InspectorView, PluginDescriptorRow};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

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
        div { class: "grid items-start gap-4 @3xl/inspector:grid-cols-[minmax(0,1fr)_22rem]",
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
                    div { class: "grid gap-2 sm:grid-cols-2",
                        for plugin in plugins {
                            PluginCard {
                                key: "{plugin.id}",
                                plugin: plugin.clone(),
                                selected: selected.as_ref().is_some_and(|cur| cur.id == plugin.id),
                            }
                        }
                    }
                }
            }
            if let Some(plugin) = selected {
                aside { class: "min-w-0 @3xl/inspector:sticky @3xl/inspector:top-0",
                    PluginDetailPanel { plugin }
                }
            }
        }
    }
}

#[component]
fn PluginCard(plugin: PluginDescriptorRow, selected: bool) -> Element {
    let id = plugin.id.clone();
    let role_label = match plugin.adapter_role {
        AdapterRole::Core => "core",
        AdapterRole::Feature => "feature",
        AdapterRole::Adapter => "adapter",
        AdapterRole::Platform => "platform",
    };
    let card_class = if selected {
        "w-full rounded-xl bg-foreground/[0.07] p-3 text-left transition-colors"
    } else {
        "w-full rounded-xl bg-foreground/[0.025] p-3 text-left transition-colors hover:bg-foreground/[0.05]"
    };

    rsx! {
        button {
            r#type: "button",
            class: "{card_class}",
            onclick: move |_| {
                let _ = send(&InspectorSelectPluginRequest {
                    plugin_id: Some(id.clone()),
                });
            },
            div { class: "flex items-center justify-between gap-2",
                span { class: "truncate text-xs font-medium text-foreground", "{plugin.name}" }
                div { class: "flex items-center gap-1.5",
                    Badge { class: "rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        "{role_label}"
                    }
                    span {
                        class: if plugin.enabled {
                            "h-2 w-2 rounded-full bg-emerald-500"
                        } else {
                            "h-2 w-2 rounded-full bg-muted-foreground/30"
                        }
                    }
                }
            }
            p { class: "mt-1 truncate font-mono text-[10px] text-muted-foreground",
                "{plugin.crate_name}"
            }
            if !plugin.dependencies.is_empty() {
                div { class: "mt-2 flex flex-wrap gap-1",
                    for dep in plugin.dependencies.iter().take(4) {
                        Badge { class: "rounded bg-foreground/[0.04] px-1.5 py-0.5 font-mono text-[9px] text-muted-foreground",
                            "{dep}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PluginDetailPanel(plugin: PluginDescriptorRow) -> Element {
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
                Button {
                    variant: ButtonVariant::Ghost,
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
                    variant: ButtonVariant::Ghost,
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
            PluginMetaList {
                title: translate("inspector-dependencies"),
                items: plugin.dependencies.clone(),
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
