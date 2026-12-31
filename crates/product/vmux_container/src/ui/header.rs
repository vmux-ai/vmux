use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_api::address::{AddressCrumb, AddressIntent, AddressOption, PageAddress};
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;

use crate::event::{ContainerChangeOperation, ContainerUiState};

use super::VmPage;
use super::controls::{Controls, Intent};
use super::details::StateLabel;
use super::navigation::{Level, Location};

#[component]
pub(super) fn Header(
    selection: String,
    panel: String,
    level: Level,
    onpanel: EventHandler<String>,
    ondelete: EventHandler<Vec<String>>,
) -> Element {
    let controls = use_context::<Controls>();
    let snapshot = ContainerUiState::from(controls);
    let mut members = Vec::new();
    let engine_level = level != Level::Vm;
    let container_level = level == Level::Containers;
    let project = selection.strip_prefix("project:");
    for entry in &snapshot.containers {
        if project.is_some_and(|project| entry.project == project) || entry.id == selection {
            members.push(entry.clone());
        }
    }
    let mut address = PageAddress {
        current: AddressOption {
            label_key: "container-vm".into(),
            icon: Some(BuiltinIcon::Computer),
            intent: Some(AddressIntent::Navigate {
                url: "vmux://vm/".into(),
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    if !selection.is_empty() {
        address.current.label = "…".into();
        address.current.label_key.clear();
        address.current.title = translate("container-title");
        address.current.icon = None;
        address.current.intent = None;
        for value in [Level::Vm, Level::Docker, Level::Containers] {
            address.views.push(AddressOption {
                label: String::from(value),
                icon: Some(BuiltinIcon::from(value)),
                intent: Some(AddressIntent::Navigate {
                    url: match value {
                        Level::Vm => VmPage::url(),
                        Level::Docker => VmPage::url_for("docker"),
                        Level::Containers => VmPage::url_for("containers"),
                    }
                    .into(),
                }),
                ..Default::default()
            });
        }
    }
    if engine_level && selection.is_empty() {
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label_key: "container-engine".into(),
                icon: Some(BuiltinIcon::Docker),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://vm/docker".into(),
                }),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    if container_level && selection.is_empty() {
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label_key: "container-title".into(),
                icon: Some(BuiltinIcon::Containers),
                intent: Some(AddressIntent::Navigate {
                    url: "vmux://vm/docker/containers".into(),
                }),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let mut toolbar = Vec::new();
    let progress = members
        .iter()
        .find(|entry| matches!(entry.state.as_str(), "starting" | "stopping" | "restarting"))
        .map(|entry| entry.state.clone());
    if let Some(first) = members.first() {
        if project.is_none() && !first.project.is_empty() {
            address.fixed.push(AddressCrumb {
                entry: AddressOption {
                    label: first.project.clone(),
                    icon: Some(BuiltinIcon::Layers),
                    intent: Some(AddressIntent::Navigate {
                        url: Location::from((
                            format!("project:{}", first.project),
                            "info".into(),
                            snapshot.containers.as_slice(),
                        ))
                        .to_string(),
                    }),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label: project
                    .unwrap_or(if first.service.is_empty() {
                        &first.name
                    } else {
                        &first.service
                    })
                    .to_string(),
                icon: Some(if project.is_some() {
                    BuiltinIcon::Layers
                } else {
                    BuiltinIcon::Container
                }),
                title: first.name.clone(),
                intent: Some(AddressIntent::Navigate {
                    url: Location::from((
                        selection.clone(),
                        "info".into(),
                        snapshot.containers.as_slice(),
                    ))
                    .to_string(),
                }),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut views = Vec::new();
        for (id, label, icon) in [
            ("info", "container-info", BuiltinIcon::Info),
            ("logs", "container-service-logs", BuiltinIcon::Terminal),
        ] {
            views.push(AddressOption {
                label_key: label.into(),
                icon: Some(icon),
                intent: Some(AddressIntent::Section { id: id.into() }),
                ..Default::default()
            });
        }
        address.fixed.push(AddressCrumb {
            entry: AddressOption {
                label_key: if panel == "logs" {
                    "container-service-logs"
                } else {
                    "container-info"
                }
                .into(),
                icon: Some(if panel == "logs" {
                    BuiltinIcon::Terminal
                } else {
                    BuiltinIcon::Info
                }),
                intent: Some(AddressIntent::Section { id: panel.clone() }),
                ..Default::default()
            },
            options: views,
            ..Default::default()
        });
        let mut start_ids = Vec::new();
        let mut stop_ids = Vec::new();
        let mut all_ids = Vec::new();
        for member in members {
            all_ids.push(member.id.clone());
            if matches!(member.state.as_str(), "running" | "restarting" | "paused") {
                stop_ids.push(member.id);
            } else {
                start_ids.push(member.id);
            }
        }
        if !start_ids.is_empty() {
            let ids = if project.is_some() {
                all_ids.clone()
            } else {
                start_ids
            };
            toolbar.push(ToolbarControl {
                icon: Some(LineIcon::Play),
                show_label: true,
                disabled: snapshot.busy,
                ..ToolbarControl::from((
                    translate(if project.is_some() {
                        "container-start-all"
                    } else {
                        "container-start-container"
                    }),
                    move |_| {
                        let _ = Controls::from((
                            controls,
                            Intent::Containers {
                                ids: ids.clone(),
                                operation: ContainerChangeOperation::Start,
                            },
                        ));
                    },
                ))
            });
        }
        if !stop_ids.is_empty() && bool::from(&snapshot) {
            toolbar.push(ToolbarControl {
                icon: Some(LineIcon::Pause),
                show_label: true,
                disabled: snapshot.busy || !bool::from(&snapshot),
                ..ToolbarControl::from((
                    translate(if project.is_some() {
                        "container-stop-all"
                    } else {
                        "container-stop-container"
                    }),
                    move |_| {
                        let _ = Controls::from((
                            controls,
                            Intent::Containers {
                                ids: stop_ids.clone(),
                                operation: ContainerChangeOperation::Stop,
                            },
                        ));
                    },
                ))
            });
            toolbar.push(ToolbarControl {
                icon: Some(LineIcon::RotateCcw),
                disabled: snapshot.busy,
                ..ToolbarControl::from((translate("container-restart"), move |_| {
                    let _ = Controls::from((
                        controls,
                        Intent::Containers {
                            ids: all_ids.clone(),
                            operation: ContainerChangeOperation::Restart,
                        },
                    ));
                }))
            });
        } else if bool::from(&snapshot) {
            toolbar.push(ToolbarControl {
                icon: Some(LineIcon::Trash),
                disabled: snapshot.busy,
                ..ToolbarControl::from((translate("container-delete"), move |_| {
                    ondelete.call(all_ids.clone())
                }))
            });
        }
    }
    rsx! {
        PageBreadcrumbs { state: address,
            onintent: move |intent| { if let AddressIntent::Section { id } = intent && matches!(id.as_str(), "info" | "logs") { onpanel.call(id); } }
        }
        if let Some(state) = progress {
            div { class: "flex h-8 items-center justify-end gap-2 px-3 text-xs text-muted-foreground", StateLabel { state } }
        } else {
            PageToolbar { controls: toolbar }
        }
    }
}
