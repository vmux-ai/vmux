#![allow(non_snake_case)]

pub use callbacks::Callbacks;

use crate::state::SessionState;
use dioxus::prelude::*;
use files_card::FilesCard;
use panel::Panel;
use vmux_ui::components::empty_state::SkeletonRows;
use vmux_ui::components::error_boundary::PaneErrorBoundary;
use vmux_ui::components::manager::{ManagerList, ManagerPage};
use vmux_ui::components::notice_banner::{NoticeBanner, NoticeTone};
use vmux_ui::i18n::translate;

mod callbacks;
mod files_card;
mod panel;
mod provider_icon;
mod recovery_card;

#[component]
pub fn Page(
    state: SessionState,
    callbacks: Callbacks,
    #[props(default)] toolbar: Option<Element>,
    #[props(default)] onkeydown: EventHandler<KeyboardEvent>,
) -> Element {
    let mut recovery_key_copied = use_signal(|| false);
    let mut github_device_code_copied = use_signal(|| false);
    let generated_empty = state.generated_recovery_key.is_empty();
    let device_code_empty = state.workflow.github_device_code.is_empty();

    use_effect(move || {
        if generated_empty {
            recovery_key_copied.set(false);
        }
        if device_code_empty {
            github_device_code_copied.set(false);
        }
    });

    rsx! {
        div {
            class: "h-full min-h-0 outline-none",
            tabindex: "-1",
            onkeydown: move |event: KeyboardEvent| onkeydown.call(event),
            ManagerPage {
                if let Some(toolbar) = toolbar {
                    {toolbar}
                }
                PaneErrorBoundary {
                    title: translate("vault-title"),
                    class: "flex-1".to_string(),
                    ManagerList {
                        if state.vault.root.is_empty() {
                            SkeletonRows {
                                count: 4,
                                row_height: 44,
                                show_trailing: true,
                                class: "p-4".to_string(),
                            }
                        } else {
                            if let Some(notice) = state.workflow.notice.as_ref() {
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
                            Panel {
                                vault: state.vault.clone(),
                                workflow: state.workflow.clone(),
                                github_device_code_copied,
                                cloud_root: state.cloud_root.clone(),
                                generated_recovery_key: state.generated_recovery_key.clone(),
                                recovery_key_copied,
                                recovery_upload_pending: state.recovery_upload_pending,
                                callbacks,
                            }
                            if state.workflow.connected {
                                FilesCard { vault: state.vault.clone() }
                            }
                        }
                    }
                }
            }
        }
    }
}
