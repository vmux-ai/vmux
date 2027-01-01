use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::command_bar::{OpenRequest, PromptRequest};
use vmux_api::open_target::OpenTarget;
use vmux_container::ui::{Callbacks, HttpExplorerView, Page, Routes, SqlExplorerView};
use vmux_container::{
    ChangeOperation, ContainerPlugin, HttpRequestTab, HttpResponseTab, HttpSession, HttpSnapshot,
    Session, Snapshot, SqlSession, SqlSnapshot,
};
use vmux_contract::address_scope::AddressScopePlugin;
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::ThemeUiState;

use self::bridge::ContainerEventBridgePlugin;
use self::contract::{
    ContainerChangeRemoveRequest, ContainerChangeRestartRequest, ContainerChangeStartRequest,
    ContainerChangeStopRequest, ContainerInspectRequest, ContainerLogFilterRequest,
    ContainerLogFilterUiState, ContainerLogsRequest, ContainerSettingsRequest,
    ContainerStartRequest, ContainerStopRequest, ContainerUiState, HttpExplorerDraftRequest,
    HttpExplorerSendRequest, HttpExplorerTabRequest, HttpExplorerUiState, SqlExplorerDraftRequest,
    SqlExplorerRunRequest, SqlExplorerUiState,
};
use self::explorer_bridge::ExplorerEventBridgePlugin;

mod bridge;
mod contract;
mod explorer_bridge;
#[cfg(test)]
mod tests;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "vm",
    aliases = ["docker", "containers"],
    component = VmPageView,
    document_url = "vmux://vm/docker/containers",
    dom_group = "vm",
    no_favicon,
    stylesheet = "/assets/index.css",
    states = [
        PageAddressUiState,
        ThemeUiState,
        ContainerUiState,
        ContainerLogFilterUiState
    ]
)]
pub(crate) struct VmPage;

#[vmux_page::page(owner = crate::plugin::Feature, page = "docker")]
pub(crate) struct DockerPage;

#[vmux_page::page(owner = crate::plugin::Feature, page = "containers")]
pub(crate) struct ContainersPage;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "http",
    component = HttpPageView,
    document_url = "vmux://http/",
    no_favicon,
    states = [
        PageAddressUiState,
        ThemeUiState,
        HttpExplorerUiState
    ]
)]
pub(crate) struct HttpPage;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "sql",
    component = SqlPageView,
    document_url = "vmux://sql/",
    no_favicon,
    states = [
        PageAddressUiState,
        ThemeUiState,
        SqlExplorerUiState
    ]
)]
pub(crate) struct SqlPage;

pub(crate) struct ContainerPagePlugin;

impl Plugin for ContainerPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            VmPage::plugin(),
            HttpPage::plugin(),
            SqlPage::plugin(),
            HostedUiPlugin::<Session>::new(VmPage::manifest()),
            HostedUiPlugin::<Session>::new(DockerPage::manifest()),
            HostedUiPlugin::<Session>::new(ContainersPage::manifest()),
            HostedUiPlugin::<HttpSession>::new(HttpPage::manifest()),
            HostedUiPlugin::<SqlSession>::new(SqlPage::manifest()),
            PageHydrationPlugin::<ContainerPlugin> {
                routes: vec![
                    (VmPage::url(), false),
                    (DockerPage::url(), false),
                    (ContainersPage::url(), true),
                ],
                marker: PhantomData,
            },
            AddressScopePlugin {
                scope: VmPage::url(),
            },
            ContainerEventBridgePlugin,
            ExplorerEventBridgePlugin,
        ));
    }
}

#[component]
fn VmPageView() -> Element {
    let ui_state = use_ui_state::<ContainerUiState>().state;
    let address = use_ui_state::<PageAddressUiState>().state;
    let log_filter_state = use_ui_state::<ContainerLogFilterUiState>().state;
    let snapshot = use_memo(move || Snapshot::from(&ui_state()));
    let route_url = use_memo(move || {
        address
            .read()
            .address
            .as_ref()
            .map(|entry| entry.url.clone())
    });
    let log_filter = use_memo(move || log_filter_state.read().pattern.clone());
    let routes = Routes {
        vm: VmPage::url(),
        docker: VmPage::url_for("docker"),
        containers: VmPage::url_for("containers"),
    };
    let callbacks = Callbacks {
        on_start_engine: EventHandler::new(move |()| {
            let _ = send(&ContainerStartRequest);
        }),
        on_stop_engine: EventHandler::new(move |()| {
            let _ = send(&ContainerStopRequest);
        }),
        on_refresh_engine_logs: EventHandler::new(move |()| {
            let _ = send(&ContainerLogsRequest);
        }),
        on_save_settings: EventHandler::new(
            move |(shared_directory, cpus, memory_mib): (String, u8, u32)| {
                let _ = send(&ContainerSettingsRequest {
                    shared_directory,
                    cpus,
                    memory_mib,
                });
            },
        ),
        on_inspect: EventHandler::new(move |(id, logs): (String, bool)| {
            let _ = send(&ContainerInspectRequest { id, logs });
        }),
        on_container_operation: EventHandler::new(
            move |(ids, operation): (Vec<String>, ChangeOperation)| match operation {
                ChangeOperation::Start => {
                    let _ = send(&ContainerChangeStartRequest { ids });
                }
                ChangeOperation::Stop => {
                    let _ = send(&ContainerChangeStopRequest { ids });
                }
                ChangeOperation::Restart => {
                    let _ = send(&ContainerChangeRestartRequest { ids });
                }
                ChangeOperation::Remove => {
                    let _ = send(&ContainerChangeRemoveRequest { ids });
                }
            },
        ),
        on_log_filter: EventHandler::new(move |pattern: String| {
            let _ = send(&ContainerLogFilterRequest { pattern });
        }),
        on_navigate: EventHandler::new(move |value: String| {
            let _ = send(&OpenRequest {
                value,
                open: Some(OpenTarget::InPlace),
            });
        }),
        on_open_external: EventHandler::new(move |value: String| {
            let _ = send(&OpenRequest {
                value,
                open: Some(OpenTarget::InNewTab),
            });
        }),
        on_prompt: EventHandler::new(move |text: String| {
            let _ = send(&PromptRequest {
                text,
                target_url: None,
                attachments: Vec::new(),
            });
        }),
    };
    rsx! {
        Page {
            state: snapshot,
            route_url,
            log_filter,
            routes,
            callbacks,
        }
    }
}

#[component]
fn HttpPageView() -> Element {
    let ui = use_ui_state::<HttpExplorerUiState>().state;
    let state = HttpSnapshot::from(&*ui.read());
    rsx! {
        HttpExplorerView {
            state,
            on_draft: move |(method, url, headers_text, body): (String, String, String, String)| {
                let _ = send(&HttpExplorerDraftRequest {
                    method,
                    url,
                    headers_text,
                    body,
                });
            },
            on_send: move |(method, url, headers_text, body): (String, String, String, String)| {
                let _ = send(&HttpExplorerSendRequest {
                    method,
                    url,
                    headers_text,
                    body,
                });
            },
            on_tab: move |(request_tab, response_tab): (
                Option<HttpRequestTab>,
                Option<HttpResponseTab>,
            )| {
                let _ = send(&HttpExplorerTabRequest {
                    request_tab,
                    response_tab,
                });
            },
        }
    }
}

#[component]
fn SqlPageView() -> Element {
    let ui = use_ui_state::<SqlExplorerUiState>().state;
    let state = SqlSnapshot::from(&*ui.read());
    rsx! {
        SqlExplorerView {
            state,
            on_draft: move |(connection, query): (String, String)| {
                let _ = send(&SqlExplorerDraftRequest { connection, query });
            },
            on_run: move |(connection, query): (String, String)| {
                let _ = send(&SqlExplorerRunRequest { connection, query });
            },
        }
    }
}
