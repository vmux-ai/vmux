#![allow(non_snake_case)]

use crate::state::{
    VaultGenerateRecoveryKeyRequest, VaultOperationKind, VaultRecoveryConfirmationRequest,
    VaultRecoveryInputRequest, VaultSnapshot, VaultWorkflowState,
};
use dioxus::prelude::*;
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::form_field::{FieldLayout, FormField};
use vmux_ui::components::manager::{ManagerButton, ManagerButtonVariant};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

#[component]
pub(super) fn RecoveryCard(
    vault: VaultSnapshot,
    workflow: VaultWorkflowState,
    generated_recovery_key: String,
    mut recovery_key_copied: Signal<bool>,
    recovery_upload_pending: bool,
) -> Element {
    let generated = generated_recovery_key.clone();
    let copy_value = generated_recovery_key.clone();
    rsx! {
        div { class: "mt-4 rounded-lg bg-foreground/[0.025] p-4",
            div { class: "flex items-start gap-3",
                svg { class: "mt-0.5 h-5 w-5 shrink-0 text-foreground/70", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                    path { d: "M21 2 13.6 9.4" }
                    circle { cx: "8", cy: "15", r: "5" }
                    path { d: "m18 5 1 1" }
                    path { d: "m15 8 1 1" }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "text-sm font-medium text-foreground", {translate("vault-recovery-key")} }
                    div { class: "mt-0.5 text-xs leading-relaxed text-muted-foreground/70", {translate("vault-recovery-key-description")} }
                }
                if vault.unlocked && !vault.recovery_enabled && generated.is_empty() {
                    ManagerButton {
                        variant: ManagerButtonVariant::Secondary,
                        disabled: workflow.pending.is_some() || !generated.is_empty(),
                        onclick: move |_| {
                            let _ = send(&VaultGenerateRecoveryKeyRequest);
                        },
                        {translate("vault-recovery-key-create")}
                    }
                }
            }
            if !generated.is_empty() {
                div { class: "mt-4 space-y-3 transition-[opacity,transform] duration-300 ease-out starting:translate-y-1 starting:opacity-0",
                    CopyButton {
                        text: copy_value,
                        label: translate("vault-recovery-key-copy-hint"),
                        feedback_ms: 0,
                        stop_propagation: false,
                        class: if recovery_key_copied() {
                            "flex w-full cursor-pointer items-center gap-3 rounded-xl bg-success/[0.08] px-3 py-3 text-left ring-1 ring-inset ring-success/25 transition-colors hover:bg-success/[0.12]"
                        } else {
                            "flex w-full cursor-pointer items-center gap-3 rounded-xl bg-foreground/[0.04] px-3 py-3 text-left ring-1 ring-inset ring-foreground/10 transition-colors hover:bg-foreground/[0.07]"
                        },
                        on_copied: move |_| recovery_key_copied.set(true),
                        children: Some(rsx! {
                            code { class: "min-w-0 flex-1 break-all font-mono text-[11px] leading-relaxed text-foreground",
                                if recovery_key_copied() {
                                    "vmux-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••-••••"
                                } else {
                                    "{generated}"
                                }
                            }
                            span { class: if recovery_key_copied() {
                                    "shrink-0 text-[11px] font-medium text-success"
                                } else {
                                    "shrink-0 text-[11px] text-muted-foreground/60"
                                },
                                if recovery_key_copied() {
                                    {translate("vault-recovery-key-copied")}
                                } else {
                                    {translate("vault-recovery-key-copy-hint")}
                                }
                            }
                        }),
                    }
                    if recovery_key_copied() {
                        div { class: "space-y-2 transition-[opacity,transform] duration-300 ease-out starting:translate-y-1 starting:opacity-0",
                            FormField {
                                label: translate("vault-recovery-key-verify"),
                                html_for: "vault-recovery-confirmation".to_string(),
                                layout: FieldLayout::Stacked,
                                error: (workflow.recovery_confirmation_complete
                                    && !workflow.recovery_confirmation_matches)
                                    .then(|| translate("vault-recovery-key-mismatch")),
                                disabled: workflow.pending.is_some(),
                                class: "py-0".to_string(),
                                input {
                                    id: "vault-recovery-confirmation",
                                    autofocus: true,
                                    class: if workflow.recovery_confirmation_complete && !workflow.recovery_confirmation_matches {
                                        "w-full rounded-xl bg-background/60 px-3 py-2.5 font-mono text-xs text-foreground outline-none ring-1 ring-inset ring-destructive/45 transition focus:ring-destructive/65"
                                    } else {
                                        "w-full rounded-xl bg-background/60 px-3 py-2.5 font-mono text-xs text-foreground outline-none ring-1 ring-inset ring-foreground/10 transition focus:ring-primary/50"
                                    },
                                    r#type: "password",
                                    value: "{workflow.recovery_confirmation}",
                                    placeholder: translate("vault-recovery-key-verify-placeholder"),
                                    disabled: workflow.pending.is_some(),
                                    oninput: move |event| {
                                        let _ = send(&VaultRecoveryConfirmationRequest {
                                            value: event.value(),
                                        });
                                    },
                                    onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                                }
                            }
                            if workflow.pending == Some(VaultOperationKind::CreateRecoveryKey) {
                                div { class: "text-[11px] text-primary", {translate("common-loading")} }
                            }
                        }
                    }
                    if recovery_upload_pending {
                        NoticeBanner {
                            tone: NoticeTone::Warning,
                            title: translate("vault-recovery-key-upload-pending"),
                            compact: true,
                        }
                    }
                }
            } else if !vault.unlocked && vault.recovery_enabled {
                div { class: "mt-4 space-y-2",
                    input {
                        class: "w-full rounded-xl bg-background/60 px-3 py-2.5 font-mono text-xs text-foreground outline-none ring-1 ring-inset ring-foreground/10 transition focus:ring-primary/50",
                        r#type: "password",
                        value: "{workflow.recovery_input}",
                        placeholder: translate("vault-recovery-key-placeholder"),
                        disabled: workflow.pending.is_some(),
                        oninput: move |event| {
                            let _ = send(&VaultRecoveryInputRequest {
                                value: event.value(),
                            });
                        },
                        onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                    }
                    if workflow.pending == Some(VaultOperationKind::UnlockRecoveryKey) {
                        div { class: "text-[11px] text-primary", {translate("common-loading")} }
                    }
                }
            } else if vault.recovery_enabled {
                div { class: "mt-3 text-xs font-medium text-success", {translate("vault-recovery-key-ready")} }
                if recovery_upload_pending {
                    NoticeBanner {
                        tone: NoticeTone::Warning,
                        title: translate("vault-recovery-key-upload-pending"),
                        compact: true,
                        class: "mt-2".to_string(),
                    }
                }
            } else if !vault.unlocked {
                div { class: "mt-3 inline-flex items-center gap-1.5 rounded-md bg-foreground/[0.05] px-2 py-1 text-[11px] text-muted-foreground",
                    {translate("vault-recovery-key-locked")}
                }
            }
        }
    }
}
