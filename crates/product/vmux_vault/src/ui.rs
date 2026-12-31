#![allow(non_snake_case)]

use crate::state::{VaultRefreshRequest, VaultUiState};
use dioxus::prelude::*;
use files_card::VaultFilesCard;
use panel::VaultPanel;
use vmux_api::input::{KeyContextRequest, KeyStroke};
use vmux_ui::components::empty_state::SkeletonRows;
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::components::manager::{ManagerList, ManagerPage};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::components::page_address::{PageToolbar, ToolbarControl};
use vmux_ui::dom::DocumentSelection;
use vmux_ui::hooks::{
    ClaimedCommand, KeyClaimed, Unclaimed, send, use_key_claim, use_theme, use_ui_state,
};
use vmux_ui::i18n::translate;

mod files_card;
mod panel;
mod provider_icon;
mod recovery_card;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::state::VaultUiState, vmux_api::input::KeyClaimsUiState],
    subtree,
    takes = vmux_ecs::PageMetadata
)]
pub struct VaultPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<VaultUiState>().state;
    let keys = use_key_claim(Unclaimed::Forwards, move || {
        vec!["page == vault".to_string()]
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });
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
        div {
            class: "h-full min-h-0 outline-none",
            tabindex: "-1",
            onkeydown: move |event: KeyboardEvent| {
                let claimed = ClaimedCommand::from((&keys, &event)).0.is_some();
                let _ = KeyClaimed::from((&keys, &event, |stroke: KeyStroke| {
                    if stroke.repeat {
                        return true;
                    }
                    if stroke.mods.ctrl
                        && !stroke.mods.alt
                        && !stroke.mods.super_key
                        && stroke.code == "KeyC"
                        && bool::from(DocumentSelection)
                    {
                        return true;
                    }
                    (stroke.mods.super_key || stroke.mods.alt) && !claimed
                }));
            },
            ManagerPage {
                PageToolbar {
                    controls: vec![ToolbarControl::from((translate("common-refresh"), move |_| {
                        let _ = send(&VaultRefreshRequest { load_repositories: false });
                    }))],
                }
                PaneErrorBoundary {
                    title: translate("vault-title"),
                    class: "flex-1".to_string(),
                    ManagerList {
                        if current.vault.root.is_empty() {
                            SkeletonRows {
                                count: 4,
                                row_height: 44,
                                show_trailing: true,
                                class: "p-4".to_string(),
                            }
                        } else {
                            if let Some(notice) = current.workflow.notice.as_ref() {
                                NoticeBanner {
                                    tone: if notice.success {
                                        NoticeTone::Success
                                    } else {
                                        NoticeTone::Error
                                    },
                                    title: if notice.message_id.is_empty() {
                                        notice.message.clone()
                                    } else {
                                        translate(&notice.message_id)
                                    },
                                    compact: true,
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
                            if current.workflow.connected {
                                VaultFilesCard { vault: current.vault.clone() }
                            }
                        }
                    }
                }
            }
        }
    }
}
