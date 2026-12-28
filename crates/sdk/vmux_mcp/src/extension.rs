#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::extension::*;
use vmux_api::service::RelaunchRequest;
use vmux_tool::state::ToolsConfirmExtensionRequest;
use vmux_ui::components::dialog::ConfirmDialog;
use vmux_ui::components::manager::{
    ManagerBadge, ManagerButton, ManagerButtonVariant, ManagerCollection, ManagerEmpty,
    ManagerItem, ManagerList, ManagerSkeleton, ManagerThumbnail, ManagerTone, ManagerToolbar,
    ManagerView,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[derive(Clone, PartialEq)]
struct Approval {
    message: String,
    permissions: Vec<String>,
}

impl From<&ExtRow> for Approval {
    fn from(extension: &ExtRow) -> Self {
        let mut permissions = extension.required_permissions.clone();
        permissions.extend(extension.required_host_permissions.iter().cloned());
        let id = if permissions.is_empty() {
            "extensions-enable-confirm"
        } else {
            "extensions-enable-permissions"
        };

        Self {
            message: translate_with(id, &[("name", TranslationValue::String(&extension.name))]),
            permissions,
        }
    }
}

#[component]
pub(crate) fn ExtensionManager(
    state: ExtensionsUiState,
    view: ManagerView,
    confirm_id: Option<String>,
) -> Element {
    let installing = &state.installing;

    rsx! {
        if state.pending {
            ManagerToolbar {
                ManagerButton {
                    variant: ManagerButtonVariant::Primary,
                    onclick: move |_| {
                        let _ = send(&RelaunchRequest);
                    },
                    {translate("extensions-relaunch")}
                }
            }
        }
        if !installing.is_empty() {
            div { class: "shrink-0 px-5 pt-3",
                for item in installing.iter() {
                    div { class: "truncate text-[10px] text-muted-foreground/70",
                        {format!(
                            "{}: {}{}",
                            item.key,
                            item.message,
                            item.pct.map(|percent| format!(" {percent}%")).unwrap_or_default()
                        )}
                    }
                }
            }
        }
        ManagerList {
            if !state.loaded {
                ManagerSkeleton {}
            } else if state.visible.is_empty() {
                ManagerEmpty {
                    title: if state.extensions.is_empty() { translate("extensions-empty") } else { translate("extensions-no-match") },
                    detail: if state.extensions.is_empty() {
                        translate("extensions-empty-detail")
                    } else {
                        translate("extensions-no-match-detail")
                    },
                }
            } else {
                ManagerCollection { view,
                    for extension in state.visible.iter() {
                        ExtensionRow {
                            key: "{extension.id}",
                            extension: extension.clone(),
                            view,
                            asking: confirm_id.as_deref() == Some(extension.id.as_str()),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ExtensionRow(extension: ExtRow, view: ManagerView, asking: bool) -> Element {
    let item = extension;
    let toggle_id = item.id.clone();
    let toggle_enabled = item.enabled;
    let needs_approval = item.needs_approval;
    let approval = Approval::from(&item);
    let name = item.name.clone();
    let remove_id = item.id.clone();
    let icon = item.icon.clone();
    let mut permissions = item.required_permissions.clone();
    permissions.extend(item.required_host_permissions.iter().cloned());
    let subtitle = if permissions.is_empty() {
        format!("v{}", item.version)
    } else {
        format!("v{} · {}", item.version, permissions.join(" · "))
    };
    let approve_id = toggle_id.clone();
    rsx! {
        ConfirmDialog {
            open: asking,
            title: name,
            description: approval.message,
            confirm_label: translate("common-enable"),
            destructive: false,
            on_confirm: move |_| {
                let _ = send(&ToolsConfirmExtensionRequest { id: None });
                let _ = send(&ExtToggleRequest {
                    id: approve_id.clone(),
                    enabled: true,
                    approve_permissions: true,
                });
            },
            on_cancel: move |_| {
                let _ = send(&ToolsConfirmExtensionRequest { id: None });
            },
            if !approval.permissions.is_empty() {
                ul { class: "mt-2 space-y-1 text-sm text-muted-foreground",
                    for permission in approval.permissions.iter() {
                        li { class: "font-mono text-xs", "{permission}" }
                    }
                }
            }
        }
        ManagerItem {
            view,
            muted: !item.enabled,
            reveal_actions_on_hover: false,
            icon: rsx! { ManagerThumbnail { src: icon, fallback: "EXT".to_string() } },
            title: item.name.clone(),
            subtitle,
            meta: rsx! {
                ManagerBadge {
                    tone: if item.enabled { ManagerTone::Green } else { ManagerTone::Neutral },
                    if item.enabled { {translate("extensions-on")} } else { {translate("extensions-off")} }
                }
            },
            actions: rsx! {
                ManagerButton {
                    variant: ManagerButtonVariant::Secondary,
                    onclick: move |_| {
                        let enabling = !toggle_enabled;
                        if enabling && needs_approval {
                            let _ = send(&ToolsConfirmExtensionRequest {
                                id: Some(toggle_id.clone()),
                            });
                            return;
                        }
                        let _ = send(&ExtToggleRequest {
                            id: toggle_id.clone(),
                            enabled: enabling,
                            approve_permissions: false,
                        });
                    },
                    if item.enabled { {translate("common-disable")} } else { {translate("common-enable")} }
                }
                ManagerButton {
                    variant: ManagerButtonVariant::Danger,
                    onclick: move |_| {
                        let _ = send(&ExtUninstallRequest { id: remove_id.clone() });
                    },
                    {translate("common-remove")}
                }
            },
        }
    }
}
