#![allow(non_snake_case)]

use crate::state::{
    VaultConnectionProvider, VaultDestination, VaultDestinationSelectRequest,
    VaultOwnerSelectRequest, VaultPrivacyRequest, VaultProviderSelectRequest, VaultRefreshRequest,
    VaultRepositoryNameRequest, VaultRepositorySelectRequest, VaultSnapshot, VaultSyncRequest,
    VaultSyncStatus, VaultUiState, VaultWorkflowConnectRequest, VaultWorkflowCreateRequest,
    VaultWorkflowState,
};
use dioxus::prelude::*;
use provider_icon::ProviderIcon;
use recovery_card::RecoveryCard;
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::manager::{
    ManagerButton, ManagerButtonVariant, ManagerList, ManagerPage, ManagerSelect,
    ManagerSelectItem, ManagerSpinner,
};
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

mod provider_icon;
mod recovery_card;

#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::VaultUiState],
    subtree,
    takes = vmux_ecs::PageMetadata
)]
pub struct VaultPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<VaultUiState>().state;
    let mut recovery_key_copied = use_signal(|| false);
    let mut github_device_code_copied = use_signal(|| false);

    use_effect(move || {
        let event = state();
        if event.generated_recovery_key.is_empty() {
            recovery_key_copied.set(false);
        }
        if event.workflow.github_device_code.is_empty() {
            github_device_code_copied.set(false);
        }
    });

    let current = state();
    rsx! {
        ManagerPage {
            PageToolbar {
                controls: vec![ToolbarControl::button(translate("common-refresh"), move |_| {
                    let _ = send(&VaultRefreshRequest { load_repositories: false });
                })],
            }
            ManagerList {
                if current.vault.root.is_empty() {
                    ManagerSpinner { detail: translate("common-loading") }
                } else {
                    if let Some(notice) = current.workflow.notice.as_ref() {
                        div {
                            class: if notice.success {
                                "rounded-lg bg-success/10 px-4 py-3 text-xs text-success"
                            } else {
                                "rounded-lg bg-ansi-1/10 px-4 py-3 text-xs text-ansi-1"
                            },
                            {if notice.message_id.is_empty() {
                                notice.message.clone()
                            } else {
                                translate(&notice.message_id)
                            }}
                        }
                    }
                    VaultPanel {
                        vault: current.vault.clone(),
                        workflow: current.workflow.clone(),
                        github_device_code_copied,
                        cloud_root: current.cloud_root.clone(),
                        generated_recovery_key: current.generated_recovery_key.clone(),
                        recovery_key_copied,
                        recovery_upload_pending: current.recovery_upload_pending,
                    }
                }
            }
        }
    }
}

#[component]
fn VaultPanel(
    vault: VaultSnapshot,
    workflow: VaultWorkflowState,
    github_device_code_copied: Signal<bool>,
    cloud_root: String,
    generated_recovery_key: String,
    recovery_key_copied: Signal<bool>,
    recovery_upload_pending: bool,
) -> Element {
    let provider = workflow.provider;
    let owner_items = workflow
        .owners
        .iter()
        .map(|owner| ManagerSelectItem {
            value: owner.value.clone(),
            label: owner.value.clone(),
        })
        .collect::<Vec<_>>();
    let repository_items = workflow
        .repositories
        .iter()
        .map(|repository| ManagerSelectItem {
            value: repository.value.clone(),
            label: if repository.empty {
                format!("{} · {}", repository.name, translate("vault-empty"))
            } else {
                repository.name.clone()
            },
        })
        .collect::<Vec<_>>();
    let status = match workflow.sync_status {
        VaultSyncStatus::Failed => translate("vault-backup-failed-short"),
        VaultSyncStatus::Changes(count) => translate_with(
            "vault-change-count",
            &[("count", TranslationValue::Number(count as i64))],
        ),
        VaultSyncStatus::Clean => translate("vault-clean"),
    };
    rsx! {
        div { class: "relative overflow-hidden rounded-lg bg-foreground/[0.03] p-5",
            div { class: "relative flex items-start gap-4",
                div { class: "grid h-11 w-11 shrink-0 place-items-center rounded-lg bg-primary/10 text-primary",
                    svg { class: "h-5.5 w-5.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                        path { d: "M12 3 4.5 6v5.5c0 4.7 3.2 8.1 7.5 9.5 4.3-1.4 7.5-4.8 7.5-9.5V6Z" }
                        path { d: "m9 12 2 2 4-4" }
                    }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "text-base font-semibold tracking-tight text-foreground/95", {translate("vault-title")} }
                    if !workflow.connected || vault.encrypted {
                        div { class: "mt-1 flex items-center gap-1.5 text-xs text-muted-foreground/70",
                            svg { class: "h-3 w-3 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                rect { x: "5", y: "11", width: "14", height: "10", rx: "2" }
                                path { d: "M8 11V7a4 4 0 0 1 8 0v4" }
                            }
                            {translate("vault-encrypted")}
                        }
                    }
                    if workflow.connected {
                        div { class: "mt-1 truncate text-xs text-muted-foreground/70", "{vault.remote}" }
                        div { class: "mt-1.5 flex gap-2 text-[10px] text-muted-foreground/60",
                            if !vault.branch.is_empty() {
                                span { "{vault.branch}" }
                            }
                            span { class: if vault.sync_failed { "text-ansi-1" } else { "" }, "{status}" }
                            if !vault.sync_failed {
                                span { {translate("vault-auto-sync")} }
                            }
                            if vault.ahead > 0 {
                                span { "↑{vault.ahead}" }
                            }
                            if vault.behind > 0 {
                                span { "↓{vault.behind}" }
                            }
                        }
                    } else {
                        div { class: "mt-1 text-xs text-muted-foreground/70", {translate("vault-description")} }
                        div { class: "mt-1.5 truncate font-mono text-[10px] text-muted-foreground/50", "{vault.root}" }
                    }
                }
                if workflow.connected {
                    ManagerButton {
                        variant: ManagerButtonVariant::Primary,
                        disabled: workflow.pending.is_some(),
                        onclick: move |_| {
                            let _ = send(&VaultSyncRequest);
                        },
                        {translate("vault-sync")}
                    }
                }
            }
            if !workflow.connected {
                div { class: "relative mt-6 overflow-hidden rounded-lg bg-foreground/[0.025] p-4",
                    div { class: "mx-auto flex w-fit flex-wrap items-center justify-center gap-1.5 rounded-lg bg-foreground/[0.04] p-1",
                        for option in VaultConnectionProvider::ALL {
                            button {
                                class: if provider == Some(option) {
                                    "grid h-12 w-12 place-items-center rounded-md bg-foreground/[0.09] text-foreground transition-colors"
                                } else {
                                    "grid h-12 w-12 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.065] hover:text-foreground"
                                },
                                title: option.name(),
                                aria_label: option.name(),
                                onclick: move |_| {
                                    let _ = send(&VaultProviderSelectRequest { provider: option });
                                },
                                ProviderIcon { provider: option }
                            }
                        }
                    }
                    if let Some(provider) = provider {
                        if !workflow.authenticated {
                            div {
                                key: "connect-{provider.name()}",
                                class: "flex min-h-52 flex-col items-center justify-center px-5 py-8 text-center transition-[opacity,transform] duration-300 ease-out starting:translate-y-2 starting:scale-[0.985] starting:opacity-0",
                                div { class: "relative grid h-20 w-20 place-items-center",
                                    div { class: "relative grid h-16 w-16 place-items-center rounded-lg bg-foreground/[0.055] text-foreground",
                                        ProviderIcon { provider, large: true }
                                    }
                                }
                                div { class: "mt-4 text-sm font-medium text-foreground/90",
                                    if workflow.connecting {
                                        {translate("common-loading")}
                                    } else {
                                        {translate("vault-not-connected")}
                                    }
                                }
                                if provider.is_github() && !workflow.github_device_code.is_empty() {
                                    button {
                                        r#type: "button",
                                        class: "group mt-4 rounded-lg bg-foreground/[0.06] px-4 py-2.5 text-foreground transition-colors hover:bg-foreground/[0.09]",
                                        title: translate("common-copy"),
                                        aria_label: translate("common-copy"),
                                        onclick: move |_| {
                                            let value = workflow.github_device_code.clone();
                                            let mut copied = github_device_code_copied;
                                            spawn(async move {
                                                if vmux_ui::platform::Platform::copy(value).await {
                                                    copied.set(true);
                                                }
                                            });
                                        },
                                        code { class: "font-mono text-base font-semibold tracking-[0.2em]", {workflow.github_device_code.clone()} }
                                    }
                                    div {
                                        class: if github_device_code_copied() {
                                            "mt-2 text-[10px] font-medium text-success"
                                        } else {
                                            "mt-2 text-[10px] text-muted-foreground/60"
                                        },
                                        if github_device_code_copied() {
                                            {translate("vault-recovery-key-copied")}
                                        } else {
                                            {translate("vault-recovery-key-copy-hint")}
                                        }
                                    }
                                }
                                if workflow.connecting {
                                    div { class: "mt-5 flex items-center gap-1.5",
                                        span { class: "h-1.5 w-1.5 rounded-full bg-primary/70 motion-safe:animate-bounce [animation-duration:1.15s]" }
                                        span { class: "h-1.5 w-1.5 rounded-full bg-primary/70 motion-safe:animate-bounce [animation-delay:120ms] [animation-duration:1.15s]" }
                                        span { class: "h-1.5 w-1.5 rounded-full bg-primary/70 motion-safe:animate-bounce [animation-delay:240ms] [animation-duration:1.15s]" }
                                    }
                                }
                            }
                        } else {
                            div {
                                key: "destination-{provider.name()}",
                                class: "pt-5 transition-[opacity,transform] duration-300 ease-out starting:translate-y-2 starting:scale-[0.985] starting:opacity-0",
                                div { class: "flex items-center justify-center gap-2 text-xs text-success",
                                    span { class: "grid h-5 w-5 place-items-center rounded-full bg-success/15",
                                        svg { class: "h-3 w-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5", stroke_linecap: "round", stroke_linejoin: "round",
                                            path { d: "m5 12 4 4L19 6" }
                                        }
                                    }
                                    if provider.is_github() {
                                        {translate_with(
                                            "vault-connected-as",
                                            &[("name", TranslationValue::String(&vault.github_owner))],
                                        )}
                                    } else {
                                        span { class: "max-w-md truncate", "{cloud_root}" }
                                    }
                                }
                                if provider == VaultConnectionProvider::Github {
                                    div { class: "mx-auto mt-4 max-w-md",
                                        ManagerSelect {
                                            items: owner_items,
                                            value: (!workflow.selected_owner.is_empty()).then(|| workflow.selected_owner.clone()),
                                            placeholder: vault.github_owner.clone(),
                                            onselect: move |value: String| {
                                                let _ = send(&VaultOwnerSelectRequest { owner: value });
                                            },
                                        }
                                    }
                                }
                                div { class: "mx-auto mt-4 grid max-w-md grid-cols-2 gap-1 rounded-lg bg-foreground/[0.04] p-1",
                                    button {
                                        class: if workflow.destination == VaultDestination::Create {
                                            "rounded-md bg-foreground/[0.08] px-4 py-2 text-xs font-medium text-foreground transition-colors"
                                        } else {
                                            "rounded-lg px-4 py-2 text-xs font-medium text-muted-foreground transition-all duration-200 hover:text-foreground"
                                        },
                                        onclick: move |_| {
                                            let _ = send(&VaultDestinationSelectRequest {
                                                destination: VaultDestination::Create,
                                            });
                                        },
                                        {translate("vault-create")}
                                    }
                                    button {
                                        class: if workflow.destination == VaultDestination::Existing {
                                            "rounded-md bg-foreground/[0.08] px-4 py-2 text-xs font-medium text-foreground transition-colors"
                                        } else {
                                            "rounded-lg px-4 py-2 text-xs font-medium text-muted-foreground transition-all duration-200 hover:text-foreground"
                                        },
                                        onclick: move |_| {
                                            let _ = send(&VaultDestinationSelectRequest {
                                                destination: VaultDestination::Existing,
                                            });
                                        },
                                        if provider == VaultConnectionProvider::Github {
                                            {translate("vault-choose-repository")}
                                        } else {
                                            {translate("vault-choose-folder")}
                                        }
                                    }
                                }
                                div { class: "mx-auto max-w-md py-4",
                                    if workflow.destination == VaultDestination::Create {
                                        div { class: "rounded-lg bg-foreground/[0.025] p-3",
                                            div { class: "flex gap-2",
                                                if provider == VaultConnectionProvider::Github {
                                                    div { class: "flex min-w-0 flex-1 items-center rounded-md bg-foreground/[0.055] focus-within:bg-foreground/[0.08]",
                                                        span { class: "shrink-0 pl-3 text-xs text-muted-foreground/60", "{workflow.selected_owner}/" }
                                                        input {
                                                            class: "min-w-0 flex-1 bg-transparent py-2.5 pl-0.5 pr-3 text-sm text-foreground outline-none placeholder:text-muted-foreground/50",
                                                            value: "{workflow.repository_name}",
                                                            placeholder: translate("vault-repository-name"),
                                                            oninput: move |event| {
                                                                let _ = send(&VaultRepositoryNameRequest {
                                                                    name: event.value(),
                                                                });
                                                            },
                                                        }
                                                    }
                                                } else {
                                                    input {
                                                        class: "min-w-0 flex-1 rounded-md bg-foreground/[0.055] px-3 py-2.5 text-sm text-foreground outline-none placeholder:text-muted-foreground/50 focus:bg-foreground/[0.08]",
                                                        value: "{workflow.repository_name}",
                                                        placeholder: translate("vault-repository-name"),
                                                        oninput: move |event| {
                                                            let _ = send(&VaultRepositoryNameRequest {
                                                                name: event.value(),
                                                            });
                                                        },
                                                    }
                                                }
                                                ManagerButton {
                                                    variant: ManagerButtonVariant::Primary,
                                                    disabled: workflow.pending.is_some() || workflow.repository_name.trim().is_empty() || (provider == VaultConnectionProvider::Github && workflow.selected_owner.is_empty()),
                                                    onclick: move |_| {
                                                        let _ = send(&VaultWorkflowCreateRequest);
                                                    },
                                                    {translate("vault-create")}
                                                }
                                            }
                                            if provider == VaultConnectionProvider::Github {
                                                label { class: "mt-3 flex cursor-pointer items-center gap-2 px-1 text-xs text-muted-foreground",
                                                    Checkbox {
                                                        checked: workflow.private,
                                                        on_checked_change: move |private| {
                                                            let _ = send(&VaultPrivacyRequest { private });
                                                        },
                                                        attributes: vec![],
                                                    }
                                                    {translate("vault-private")}
                                                }
                                                if !workflow.private {
                                                    div { class: "mt-2 px-1 text-[10px] text-amber-600 dark:text-amber-300", {translate("vault-public-warning")} }
                                                }
                                            }
                                        }
                                    } else {
                                        div { class: "rounded-lg bg-foreground/[0.025] p-3",
                                            if provider == VaultConnectionProvider::Github {
                                                div { class: "flex gap-2",
                                                    div { class: "min-w-0 flex-1",
                                                        ManagerSelect {
                                                            items: repository_items,
                                                            value: (!workflow.selected_repository.is_empty()).then(|| workflow.selected_repository.clone()),
                                                            placeholder: translate("vault-choose-repository"),
                                                            onselect: move |repository| {
                                                                let _ = send(&VaultRepositorySelectRequest { repository });
                                                            },
                                                        }
                                                    }
                                                    ManagerButton {
                                                        variant: ManagerButtonVariant::Primary,
                                                        disabled: workflow.pending.is_some() || workflow.selected_repository.is_empty(),
                                                        onclick: move |_| {
                                                            let _ = send(&VaultWorkflowConnectRequest);
                                                        },
                                                        {translate("vault-use-repository")}
                                                    }
                                                }
                                            } else {
                                                button {
                                                    class: "flex w-full items-center justify-center gap-2 rounded-md bg-foreground/[0.055] px-4 py-3 text-xs font-medium text-foreground transition-colors hover:bg-foreground/[0.085]",
                                                    disabled: workflow.pending.is_some(),
                                                    onclick: move |_| {
                                                        let _ = send(&VaultWorkflowConnectRequest);
                                                    },
                                                    svg { class: "h-4 w-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                        path { d: "M3 7h5l2 2h11v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" }
                                                        path { d: "M3 7V5a2 2 0 0 1 2-2h3l2 2h4" }
                                                    }
                                                    {translate("vault-choose-folder")}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        div { class: "flex min-h-52 flex-col items-center justify-center px-5 py-10 text-center transition-[opacity,transform] duration-300 ease-out starting:translate-y-2 starting:scale-[0.985] starting:opacity-0",
                            div { class: "text-sm font-medium text-foreground/85", {translate("vault-connect")} }
                            div { class: "mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground/60", {translate("vault-description")} }
                        }
                    }
                }
                if !vault.error.is_empty() {
                    div { class: "relative mt-3 text-center text-[10px] text-amber-600 dark:text-amber-300", "{vault.error}" }
                }
            } else {
                RecoveryCard {
                    vault: vault.clone(),
                    workflow: workflow.clone(),
                    generated_recovery_key: generated_recovery_key.clone(),
                    recovery_key_copied,
                    recovery_upload_pending,
                }
            }
        }
    }
}
