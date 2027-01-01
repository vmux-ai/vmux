use std::collections::BTreeSet;

use dioxus::prelude::*;
use vmux_ui::components::manager::{
    ManagerButton, ManagerButtonVariant, ManagerCard, ManagerCollection, ManagerDetails,
    ManagerEmpty, ManagerList, ManagerRow, ManagerSection, ManagerSpinner, ManagerView,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::sources::{HomebrewSourceCard, McpRegistryCard};
use super::{ToolEntry, ToolThumbnail};
use vmux_tool::state::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, Item, LinkRequest,
    OperationKey, OperationKind, OperationNotice, Provider, ProviderMetadata, SelectionKey, Status,
    ToolsSelectRequest, ToolsUiState, UninstallRequest, UnlinkRequest, UpdateRequest,
};

#[component]
pub(super) fn ToolManager(state: ToolsUiState, view: ManagerView) -> Element {
    let current = state;
    let pending = current.pending.into_iter().collect::<BTreeSet<_>>();
    let notice = current.notice;
    let selection = current.selected;
    let snapshot = &current.snapshot;
    let tools_view = &current.view;
    let mut installed = Vec::new();
    let mut available = Vec::new();
    for category in &tools_view.categories {
        let Some(provider) = snapshot
            .providers
            .iter()
            .find(|provider| provider.provider == category.provider)
        else {
            continue;
        };
        for item in &category.items {
            let entry = ToolEntry {
                item: item.clone(),
                provider: provider.clone(),
            };
            if matches!(item.status, Status::Installed | Status::Outdated) {
                installed.push(entry);
            } else {
                available.push(entry);
            }
        }
    }
    let selected_tool = selection.as_ref().and_then(|selection| {
        tools_view.categories.iter().find_map(|category| {
            let item = category
                .items
                .iter()
                .find(|item| selection.provider == item.provider && selection.id == item.id)?;
            let provider = snapshot
                .providers
                .iter()
                .find(|provider| provider.provider == category.provider)?;
            Some((item.clone(), provider.clone()))
        })
    });
    rsx! {
        div { class: "relative flex min-h-0 flex-1 overflow-hidden bg-background",
            ManagerList {
                    if tools_view.show_brewfile {
                        HomebrewSourceCard {
                            root: snapshot.root.clone(),
                        }
                    }
                    if !tools_view.mcp_config.is_empty() {
                        McpRegistryCard {
                            config_path: tools_view.mcp_config.clone(),
                            draft: current.mcp_draft.clone(),
                        }
                    }
                    if let Some(result) = notice {
                        ToolNoticeBanner { notice: result }
                    }
                    if !snapshot.error.is_empty() {
                        div { class: "whitespace-pre-wrap rounded-xl bg-warning/10 px-4 py-3 text-xs text-warning ring-1 ring-inset ring-warning/20",
                            "{snapshot.error}"
                        }
                    }
                    if !snapshot.loaded {
                        ManagerSpinner { detail: translate("tools-scanning") }
                    } else if tools_view.visible_count == 0 {
                        ManagerEmpty {
                            title: translate("tools-empty"),
                            detail: translate("tools-empty-detail"),
                        }
                    } else {
                        if !installed.is_empty() {
                            ToolSection {
                                label: translate("common-installed"),
                                entries: installed,
                                view,
                                selection: selection.clone(),
                                pending: pending.clone(),
                                onselect: move |selection| {
                                    let _ = send(&ToolsSelectRequest {
                                        selection: Some(selection),
                                    });
                                },
                            }
                        }
                        if !available.is_empty() {
                            ToolSection {
                                label: translate("tools-status-available"),
                                entries: available,
                                view,
                                selection,
                                pending: pending.clone(),
                                onselect: move |selection| {
                                    let _ = send(&ToolsSelectRequest {
                                        selection: Some(selection),
                                    });
                                },
                            }
                        }
                    }
            }
            if let Some((item, provider)) = selected_tool {
                ToolDetails {
                    item,
                    provider,
                    pending: pending.clone(),
                    onclose: move |_| {
                        let _ = send(&ToolsSelectRequest { selection: None });
                    },
                }
            }
        }
    }
}

#[component]
fn ToolNoticeBanner(notice: OperationNotice) -> Element {
    let message = if notice.success {
        let id = notice.operation.item_id.as_str();
        match notice.operation.kind {
            OperationKind::Apply => translate("tools-result-applied"),
            OperationKind::Import => translate("tools-result-imported"),
            kind => translate_with(
                match kind {
                    OperationKind::Install => "tools-result-installed",
                    OperationKind::Update => "tools-result-updated",
                    OperationKind::Uninstall => "tools-result-uninstalled",
                    OperationKind::Forget => "tools-result-forgotten",
                    OperationKind::Adopt => "tools-result-managed",
                    OperationKind::Link => "tools-result-linked",
                    OperationKind::Unlink => "tools-result-unlinked",
                    OperationKind::Apply | OperationKind::Import => unreachable!(),
                },
                &[("name", TranslationValue::String(id))],
            ),
        }
    } else {
        notice.message
    };
    rsx! {
        div {
            class: if notice.success {
                "rounded-xl bg-success/10 px-4 py-3 text-xs text-success ring-1 ring-inset ring-success/20"
            } else {
                "rounded-xl bg-destructive/10 px-4 py-3 text-xs text-destructive ring-1 ring-inset ring-destructive/20"
            },
            "{message}"
        }
    }
}

#[component]
fn ToolSection(
    label: String,
    entries: Vec<ToolEntry>,
    view: ManagerView,
    selection: Option<SelectionKey>,
    pending: BTreeSet<OperationKey>,
    onselect: EventHandler<SelectionKey>,
) -> Element {
    let count = entries.len();
    rsx! {
        ManagerSection { label, count,
            ManagerCollection { view,
                for entry in entries {
                    if view == ManagerView::Grid {
                        ToolCard {
                            key: "{entry.provider.provider.0}:{entry.item.id}",
                            item: entry.item.clone(),
                            provider: entry.provider,
                            selected: selection.as_ref().is_some_and(|selected| {
                                selected.provider == entry.item.provider && selected.id == entry.item.id
                            }),
                            pending: pending.clone(),
                            onselect,
                        }
                    } else {
                        ToolRow {
                            key: "{entry.provider.provider.0}:{entry.item.id}",
                            item: entry.item.clone(),
                            provider: entry.provider,
                            selected: selection.as_ref().is_some_and(|selected| {
                                selected.provider == entry.item.provider && selected.id == entry.item.id
                            }),
                            pending: pending.clone(),
                            onselect,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ToolRow(
    item: Item,
    provider: ProviderMetadata,
    selected: bool,
    pending: BTreeSet<OperationKey>,
    onselect: EventHandler<SelectionKey>,
) -> Element {
    let version = item.version.clone().unwrap_or_default();
    let show_icon = provider.thumbnails;
    let selection = SelectionKey {
        provider: item.provider.clone(),
        id: item.id.clone(),
    };
    rsx! {
        ManagerRow {
            show_icon,
            icon_surface: provider.provider.0 != "acp",
            selected,
            reveal_actions_on_hover: true,
            onselect: move |_| onselect.call(selection.clone()),
            icon: rsx! {
                ToolThumbnail {
                    item: item.clone(),
                    provider: provider.clone(),
                    class: "size-7 text-[8px]".to_string(),
                }
            },
            title: item.name.clone(),
            subtitle: version,
            meta: rsx! {
                ToolMeta { item: item.clone(), provider: provider.clone() }
            },
            actions: rsx! {
                ToolQuickInstall { item: item.clone(), pending }
            },
        }
    }
}

#[component]
fn ToolCard(
    item: Item,
    provider: ProviderMetadata,
    selected: bool,
    pending: BTreeSet<OperationKey>,
    onselect: EventHandler<SelectionKey>,
) -> Element {
    let version = item.version.clone().unwrap_or_default();
    let selection = SelectionKey {
        provider: item.provider.clone(),
        id: item.id.clone(),
    };
    rsx! {
        ManagerCard {
            show_icon: provider.thumbnails,
            icon_surface: provider.provider.0 != "acp",
            selected,
            reveal_actions_on_hover: true,
            onselect: move |_| onselect.call(selection.clone()),
            icon: rsx! {
                ToolThumbnail {
                    item: item.clone(),
                    provider: provider.clone(),
                    class: "size-10 text-[10px]".to_string(),
                }
            },
            title: item.name.clone(),
            subtitle: version,
            actions: rsx! {
                ToolQuickInstall { item: item.clone(), pending }
            },
            meta: rsx! {
                ToolMeta { item: item.clone(), provider }
            },
        }
    }
}

#[component]
fn ToolQuickInstall(item: Item, pending: BTreeSet<OperationKey>) -> Element {
    if !item.operations.contains(&OperationKind::Install) {
        return rsx! {};
    }
    let operation = OperationKey {
        provider: item.provider.clone(),
        kind: OperationKind::Install,
        item_id: item.id.clone(),
    };
    let disabled = pending.contains(&operation);
    let provider = item.provider;
    let id = item.id;
    rsx! {
        button {
            r#type: "button",
            class: "flex size-6 shrink-0 items-center justify-center rounded-md bg-foreground/[0.04] text-muted-foreground/70 opacity-60 transition-[background-color,color,opacity] hover:bg-foreground/[0.10] hover:text-foreground hover:opacity-100 disabled:pointer-events-none disabled:opacity-25",
            title: translate("common-install"),
            aria_label: translate("common-install"),
            disabled,
            onclick: move |event| {
                event.stop_propagation();
                let _ = send(&InstallRequest {
                    provider: provider.clone(),
                    id: id.clone(),
                });
            },
            LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
        }
    }
}

#[component]
fn ToolDetails(
    item: Item,
    provider: ProviderMetadata,
    pending: BTreeSet<OperationKey>,
    onclose: EventHandler<MouseEvent>,
) -> Element {
    let version = item.version.clone().unwrap_or_default();
    let provider_title = if provider.title_message_id.is_empty() {
        provider.title.clone()
    } else {
        translate(&provider.title_message_id)
    };
    rsx! {
        ManagerDetails {
            show_icon: provider.thumbnails,
            icon: rsx! {
                ToolThumbnail {
                    item: item.clone(),
                    provider: provider.clone(),
                    class: "size-9 text-[9px]".to_string(),
                }
            },
            title: item.name.clone(),
            subtitle: version,
            onclose,
            actions: rsx! {
                if !item.operations.is_empty() {
                    ToolActions { item: item.clone(), pending }
                }
            },
            div {
                if !item.detail.is_empty() {
                    p { class: "mb-4 whitespace-pre-wrap text-xs leading-5 text-muted-foreground", "{item.detail}" }
                }
                section { class: "rounded-lg bg-foreground/[0.035] p-3",
                    div { class: "flex flex-wrap items-center gap-1.5",
                        ToolMeta { item: item.clone(), provider: provider.clone() }
                    }
                    div { class: "mt-3 break-all font-mono text-[10px] text-muted-foreground/65", "{item.id}" }
                    div { class: "mt-2 text-[10px] text-muted-foreground/60", "{provider_title}" }
                }
            }
        }
    }
}

#[component]
fn ToolMeta(item: Item, provider: ProviderMetadata) -> Element {
    let status_dot = match item.status {
        Status::Installed => "bg-success",
        Status::Outdated => "bg-warning",
        Status::Conflict | Status::Failed => "bg-rose-500",
        Status::Missing => "bg-muted-foreground/40",
        Status::Available => "bg-primary/70",
    };
    let status_label = translate(match item.status {
        Status::Available => "tools-status-available",
        Status::Installed => "common-installed",
        Status::Outdated => "lsp-status-outdated",
        Status::Missing => "tools-status-missing",
        Status::Conflict => "tools-status-conflict",
        Status::Failed => "common-failed",
    });
    rsx! {
        span { class: "shrink-0 text-[10px] text-muted-foreground/60", "{provider.short_label}" }
        if item.managed {
            span { class: "shrink-0 text-[10px] text-muted-foreground/60", {format!("· {}", translate("tools-managed"))} }
        }
        span { class: "flex shrink-0 items-center gap-1 text-[10px] text-muted-foreground/70",
            span { class: "size-1.5 rounded-full {status_dot}" }
            "{status_label}"
        }
    }
}

#[component]
fn ToolActions(item: Item, pending: BTreeSet<OperationKey>) -> Element {
    let provider_id = item.provider.clone();
    let id = item.id.clone();
    rsx! {
        for kind in item.operations.iter().copied() {
            {
                let operation_id = id.clone();
                let operation_provider = provider_id.clone();
                let operation = OperationKey {
                    provider: operation_provider.clone(),
                    kind,
                    item_id: operation_id.clone(),
                };
                let key = format!("{}:{kind:?}:{operation_id}", provider_id.0);
                rsx! {
                    ToolActionButton {
                        key: "{key}",
                        kind,
                        provider: operation_provider,
                        id: operation_id,
                        disabled: pending.contains(&operation),
                    }
                }
            }
        }
    }
}

#[component]
fn ToolActionButton(
    kind: OperationKind,
    provider: Provider,
    id: String,
    disabled: bool,
) -> Element {
    let variant = match kind {
        OperationKind::Install | OperationKind::Link => ManagerButtonVariant::Primary,
        OperationKind::Uninstall | OperationKind::Forget | OperationKind::Unlink => {
            ManagerButtonVariant::Danger
        }
        _ => ManagerButtonVariant::Secondary,
    };
    let label = translate(match kind {
        OperationKind::Install => "common-install",
        OperationKind::Update => "common-update",
        OperationKind::Uninstall => "common-uninstall",
        OperationKind::Forget => "tools-forget",
        OperationKind::Adopt => "tools-manage",
        OperationKind::Link => "tools-link",
        OperationKind::Unlink => "tools-unlink",
        OperationKind::Apply => "tools-apply",
        OperationKind::Import => "tools-import",
    });
    rsx! {
        ManagerButton {
            variant,
            disabled,
            onclick: move |_| {
                let provider = provider.clone();
                let id = id.clone();
                let _ = match kind {
                    OperationKind::Install => send(&InstallRequest { provider, id }),
                    OperationKind::Update => send(&UpdateRequest { provider, id }),
                    OperationKind::Uninstall => send(&UninstallRequest { provider, id }),
                    OperationKind::Forget => send(&ForgetRequest { provider, id }),
                    OperationKind::Adopt => send(&AdoptRequest {
                        provider,
                        id,
                        value: String::new(),
                    }),
                    OperationKind::Link => send(&LinkRequest { provider, id }),
                    OperationKind::Unlink => send(&UnlinkRequest { provider, id }),
                    OperationKind::Apply => send(&ApplyRequest { provider }),
                    OperationKind::Import => send(&ImportRequest {
                        provider,
                        value: String::new(),
                    }),
                };
            },
            "{label}"
        }
    }
}
