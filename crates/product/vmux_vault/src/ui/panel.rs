#![allow(non_snake_case)]

use super::provider_icon::ProviderIcon;
use super::recovery_card::RecoveryCard;
use crate::state::{
    VaultConnectionProvider, VaultDestination, VaultDestinationSelectRequest,
    VaultOwnerSelectRequest, VaultPrivacyRequest, VaultProviderSelectRequest,
    VaultRepositoryNameRequest, VaultRepositorySelectRequest, VaultSnapshot, VaultSyncRequest,
    VaultSyncStatus, VaultWorkflowConnectRequest, VaultWorkflowCreateRequest, VaultWorkflowState,
};
use dioxus::prelude::*;
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::components::input::{Input, InputGroup, InputSize};
use vmux_ui::components::manager::{
    ManagerButton, ManagerButtonVariant, ManagerSelect, ManagerSelectItem,
};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::components::tab_strip::{TabStrip, TabStripItem};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn VaultPanel(
    vault: VaultSnapshot,
    workflow: VaultWorkflowState,
    github_device_code_copied: Signal<bool>,
    cloud_root: String,
    generated_recovery_key: String,
    recovery_key_copied: Signal<bool>,
    recovery_upload_pending: bool,
) -> Element {
    let provider = workflow.provider;
    let provider_name = provider.map(<&str>::from).unwrap_or_default();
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
    let active_destination = match workflow.destination {
        VaultDestination::Create => "create",
        VaultDestination::Existing => "existing",
    };
    let existing_label = if provider == Some(VaultConnectionProvider::Github) {
        translate("vault-choose-repository")
    } else {
        translate("vault-choose-folder")
    };
    let destination_tabs = vec![
        TabStripItem {
            id: "create".into(),
            label: translate("vault-create"),
            active: workflow.destination == VaultDestination::Create,
            ..Default::default()
        },
        TabStripItem {
            id: "existing".into(),
            label: existing_label,
            active: workflow.destination == VaultDestination::Existing,
            ..Default::default()
        },
    ];

    rsx! {
        div { class: "relative overflow-hidden rounded-lg border border-border/60 bg-card/45 p-5",
            div { class: "relative flex items-start gap-4",
                div { class: "grid h-10 w-10 shrink-0 place-items-center rounded-lg border border-border/60 bg-foreground/[0.03] text-foreground/80",
                    LineIconView { icon: LineIcon::ShieldCheck, class: "h-5 w-5".to_string() }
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
                        div { class: "mt-1 truncate font-mono text-xs text-muted-foreground/75", "{vault.remote}" }
                        div { class: "mt-2 flex flex-wrap items-center gap-2 text-xs text-muted-foreground/75",
                            if !vault.branch.is_empty() {
                                span { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[11px] font-medium text-foreground/85", "{vault.branch}" }
                            }
                            span { class: if vault.sync_failed { "text-destructive" } else { "" }, "{status}" }
                            if !vault.sync_failed {
                                span { class: "text-muted-foreground/45", "·" }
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
                        div {
                            class: "mt-1 text-xs text-muted-foreground/70",
                            title: "{vault.root}",
                            {translate("vault-description")}
                        }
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
                div { class: "relative mt-5 overflow-hidden rounded-lg border border-border/60 bg-background/60 p-4",
                    div { class: "mx-auto flex w-fit flex-wrap items-center justify-center gap-1 rounded-lg border border-border/60 bg-foreground/[0.03] p-1",
                        for option in VaultConnectionProvider::ALL {
                            button {
                                class: if provider == Some(option) {
                                    "grid h-11 w-11 place-items-center rounded-md bg-card text-foreground shadow-xs ring-1 ring-border/70 transition-colors"
                                } else {
                                    "grid h-11 w-11 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.05] hover:text-foreground"
                                },
                                title: <&str>::from(option),
                                aria_label: <&str>::from(option),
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
                                key: "connect-{provider_name}",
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
                                if provider == VaultConnectionProvider::Github && !workflow.github_device_code.is_empty() {
                                    CopyButton {
                                        text: workflow.github_device_code.clone(),
                                        label: translate("common-copy"),
                                        feedback_ms: 0,
                                        stop_propagation: false,
                                        class: "group mt-4 rounded-lg bg-foreground/[0.06] px-4 py-2.5 text-foreground transition-colors hover:bg-foreground/[0.09]".to_string(),
                                        on_copied: move |_| {
                                            let mut copied = github_device_code_copied;
                                            copied.set(true);
                                        },
                                        children: Some(rsx! {
                                            code { class: "font-mono text-base font-semibold tracking-[0.2em]", {workflow.github_device_code.clone()} }
                                        }),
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
                                    div { class: "mt-5 flex items-center justify-center",
                                        vmux_ui::components::progress::LoadingIcon { class: "size-4 text-muted-foreground".to_string() }
                                    }
                                }
                            }
                        } else {
                            div {
                                key: "destination-{provider_name}",
                                class: "pt-5 transition-[opacity,transform] duration-300 ease-out starting:translate-y-2 starting:scale-[0.985] starting:opacity-0",
                                div { class: "flex items-center justify-center gap-2 text-xs text-success",
                                    span { class: "grid h-5 w-5 place-items-center rounded-full bg-success/15",
                                        LineIconView { icon: LineIcon::Check, class: "h-3 w-3".to_string() }
                                    }
                                    if provider == VaultConnectionProvider::Github {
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
                                div { class: "mx-auto mt-4 max-w-md",
                                    TabStrip {
                                        items: destination_tabs,
                                        active_id: Some(active_destination.to_string()),
                                        aria_label: translate("vault-connect"),
                                        class: "justify-center rounded-lg border border-border/60 bg-foreground/[0.03] p-1".to_string(),
                                        on_select: move |id: String| {
                                            let destination = if id == "existing" {
                                                VaultDestination::Existing
                                            } else {
                                                VaultDestination::Create
                                            };
                                            let _ = send(&VaultDestinationSelectRequest { destination });
                                        },
                                    }
                                }
                                div { class: "mx-auto max-w-md py-4",
                                    if workflow.destination == VaultDestination::Create {
                                        div { class: "rounded-lg border border-border/60 bg-card/55 p-3",
                                            div { class: "flex gap-2",
                                                if provider == VaultConnectionProvider::Github {
                                                    InputGroup {
                                                        size: InputSize::Md,
                                                        class: "min-w-0 flex-1".to_string(),
                                                        leading: rsx! {
                                                            span { class: "shrink-0 pl-2.5 text-xs text-muted-foreground/75", "{workflow.selected_owner}/" }
                                                        },
                                                        Input {
                                                            size: InputSize::Md,
                                                            class: "pl-0.5",
                                                            value: "{workflow.repository_name}",
                                                            placeholder: translate("vault-repository-name"),
                                                            oninput: move |event: FormEvent| {
                                                                let _ = send(&VaultRepositoryNameRequest {
                                                                    name: event.value(),
                                                                });
                                                            },
                                                            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                                                        }
                                                    }
                                                } else {
                                                    Input {
                                                        size: InputSize::Md,
                                                        class: "min-w-0 flex-1",
                                                        value: "{workflow.repository_name}",
                                                        placeholder: translate("vault-repository-name"),
                                                        oninput: move |event: FormEvent| {
                                                            let _ = send(&VaultRepositoryNameRequest {
                                                                name: event.value(),
                                                            });
                                                        },
                                                        onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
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
                                                    }
                                                    {translate("vault-private")}
                                                }
                                                if !workflow.private {
                                                    NoticeBanner {
                                                        tone: NoticeTone::Warning,
                                                        title: translate("vault-public-warning"),
                                                        compact: true,
                                                        class: "mt-2".to_string(),
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        div { class: "rounded-lg border border-border/60 bg-card/55 p-3",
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
                                                    class: "flex w-full items-center justify-center gap-2 rounded-md border border-border/70 bg-background px-4 py-2.5 text-xs font-medium text-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.04]",
                                                    disabled: workflow.pending.is_some(),
                                                    onclick: move |_| {
                                                        let _ = send(&VaultWorkflowConnectRequest);
                                                    },
                                                    LineIconView { icon: LineIcon::Folder, class: "h-4 w-4".to_string() }
                                                    {translate("vault-choose-folder")}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        EmptyState {
                            icon: Some(LineIcon::ShieldCheck),
                            title: translate("vault-connect"),
                            description: translate("vault-description"),
                            class: "min-h-52 py-10".to_string(),
                        }
                    }
                }
                if !vault.error.is_empty() {
                    NoticeBanner {
                        tone: NoticeTone::Warning,
                        title: vault.error,
                        compact: true,
                        class: "relative mt-3".to_string(),
                    }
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
