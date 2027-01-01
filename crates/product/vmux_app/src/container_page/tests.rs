use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use bevy_app::App;
use dioxus::core::{AttributeValue, ElementId, Mutation, VirtualDom};
use dioxus::html::{
    EventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
};
use dioxus::prelude::Event;
use rkyv::rancor;
use vmux_api::address::{
    AddressIntent, PageAddress, PageAddressPublish, PageAddressUiState, PageAddressUiStatePatch,
};
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::OpenTarget;
use vmux_api::{BinEvent, UiStateFrame};
use vmux_container::ui::{Level, Location, LocationUrl, Routes};
use vmux_container::{ContainerPlugin, Entry};
use vmux_ecs::page::HostsPage;
use vmux_ecs::{
    PageHydration, PageHydrationState, PageMetadata, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcPlugin, UiState,
};
use vmux_job::JobsPlugin;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

use crate::plugin::{Feature as AppFeature, VmuxEcsPlugin};

use super::contract::{
    ContainerChangeOperation, ContainerChangeRemoveRequest, ContainerChangeRestartRequest,
    ContainerChangeStartRequest, ContainerChangeStopRequest, ContainerEntry,
    ContainerInspectRequest, ContainerStartRequest, ContainerStopRequest, ContainerUiState,
};
use super::{ContainerPagePlugin, VmPage, VmPageView};

#[derive(Default)]
struct Host {
    listeners: RefCell<Vec<(String, BytesListener)>>,
    starts: Cell<usize>,
    stops: Cell<usize>,
    addresses: RefCell<Vec<PageAddress>>,
    inspections: RefCell<Vec<ContainerInspectRequest>>,
    commands: RefCell<Vec<(Vec<String>, ContainerChangeOperation)>>,
    opens: RefCell<Vec<OpenRequest>>,
}

impl Host {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let send_host = Rc::clone(self);
        let listen_host = Rc::clone(self);
        HostBinding::from(PageHost {
            send: Box::new(move |id, bytes| {
                if id == OpenRequest::id() {
                    send_host
                        .opens
                        .borrow_mut()
                        .push(rkyv::from_bytes::<OpenRequest, rancor::Error>(bytes).unwrap());
                } else if id == PageAddressPublish::id() {
                    let request =
                        rkyv::from_bytes::<PageAddressPublish, rancor::Error>(bytes).unwrap();
                    send_host.addresses.borrow_mut().push(request.address);
                } else if id == ContainerStartRequest::id() {
                    let _ =
                        rkyv::from_bytes::<ContainerStartRequest, rancor::Error>(bytes).unwrap();
                    send_host.starts.set(send_host.starts.get() + 1);
                } else if id == ContainerStopRequest::id() {
                    let _ = rkyv::from_bytes::<ContainerStopRequest, rancor::Error>(bytes).unwrap();
                    send_host.stops.set(send_host.stops.get() + 1);
                } else if id == ContainerChangeStartRequest::id() {
                    let request =
                        rkyv::from_bytes::<ContainerChangeStartRequest, rancor::Error>(bytes)
                            .unwrap();
                    send_host
                        .commands
                        .borrow_mut()
                        .push((request.ids, ContainerChangeOperation::Start));
                } else if id == ContainerChangeStopRequest::id() {
                    let request =
                        rkyv::from_bytes::<ContainerChangeStopRequest, rancor::Error>(bytes)
                            .unwrap();
                    send_host
                        .commands
                        .borrow_mut()
                        .push((request.ids, ContainerChangeOperation::Stop));
                } else if id == ContainerChangeRestartRequest::id() {
                    let request =
                        rkyv::from_bytes::<ContainerChangeRestartRequest, rancor::Error>(bytes)
                            .unwrap();
                    send_host
                        .commands
                        .borrow_mut()
                        .push((request.ids, ContainerChangeOperation::Restart));
                } else if id == ContainerChangeRemoveRequest::id() {
                    let request =
                        rkyv::from_bytes::<ContainerChangeRemoveRequest, rancor::Error>(bytes)
                            .unwrap();
                    send_host
                        .commands
                        .borrow_mut()
                        .push((request.ids, ContainerChangeOperation::Remove));
                } else if id == ContainerInspectRequest::id() {
                    send_host.inspections.borrow_mut().push(
                        rkyv::from_bytes::<ContainerInspectRequest, rancor::Error>(bytes).unwrap(),
                    );
                }
                Ok(())
            }),
            listen: Box::new(move |id, listener| {
                listen_host
                    .listeners
                    .borrow_mut()
                    .push((id.to_string(), listener));
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}

#[test]
fn vm_routes_restore_group_and_container_views_without_losing_names() {
    let routes = Routes {
        vm: VmPage::url(),
        docker: VmPage::url_for("docker"),
        containers: VmPage::url_for("containers"),
    };
    let entries = vec![Entry {
        id: "aaaaaaaaaaaa".into(),
        project: "cloud + 開発".into(),
        ..Default::default()
    }];
    for (selection, panel, suffix) in [
        (
            "project:cloud + 開発",
            "info",
            "/groups/cloud%20+%20%E9%96%8B%E7%99%BA/info",
        ),
        (
            "aaaaaaaaaaaa",
            "logs",
            "/groups/cloud%20+%20%E9%96%8B%E7%99%BA/containers/aaaaaaaaaaaa/logs",
        ),
    ] {
        let location = Location::from((selection.into(), panel.into(), entries.as_slice()));
        let url = LocationUrl::from((&location, routes)).0;
        assert_eq!(url, format!("vmux://vm/docker/containers{suffix}"));
        assert_eq!(
            Location::try_from((url.as_str(), routes)).ok(),
            Some(location)
        );
    }
    assert_eq!(
        Location::try_from(("vmux://docker/containers", routes))
            .unwrap()
            .selection,
        ""
    );
    assert!(Location::try_from(("vmux://vm/docker/images", routes)).is_err());
    assert!(Location::try_from(("vmux://vm/kubernetes/containers", routes)).is_err());
}

struct Preview {
    host: Rc<Host>,
    dom: VirtualDom,
    controls: HashMap<String, ElementId>,
    sidebar_blocked: bool,
    replacements: usize,
}

impl Preview {
    fn new() -> Self {
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        let host = Rc::new(Host::default());
        let mut dom = VirtualDom::new(VmPageView);
        dom.provide_root_context(host.binding());
        let edits = dom.rebuild_to_vec();
        let mut preview = Self {
            host,
            dom,
            controls: HashMap::new(),
            sidebar_blocked: false,
            replacements: 0,
        };
        preview.apply(edits.edits);
        preview.render();
        preview
    }

    fn publish(&mut self, state: ContainerUiState) -> String {
        let frame = UiStateFrame::<ContainerUiState, ContainerUiState>::Snapshot(state);
        let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
        let mut found = false;
        for (id, listener) in self.host.listeners.borrow_mut().iter_mut() {
            if id == ContainerUiState::id() {
                listener(&bytes);
                found = true;
            }
        }
        assert!(found, "the page must subscribe to its snapshot");
        self.render()
    }

    fn address(&mut self, url: &str) -> String {
        let frame = UiStateFrame::<PageAddressUiState, PageAddressUiStatePatch>::Snapshot(
            PageAddressUiState {
                address: Some(PageAddress {
                    url: url.into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
        let mut found = false;
        for (id, listener) in self.host.listeners.borrow_mut().iter_mut() {
            if id == PageAddressUiState::id() {
                listener(&bytes);
                found = true;
            }
        }
        assert!(found, "the page must subscribe to its address");
        self.render()
    }

    fn apply(&mut self, edits: Vec<Mutation>) {
        for edit in edits {
            if matches!(&edit, Mutation::ReplaceWith { .. }) {
                self.replacements += 1;
            }
            if let Mutation::SetAttribute {
                name: "inert",
                value,
                ..
            } = &edit
            {
                self.sidebar_blocked = !matches!(value, AttributeValue::None);
            }
            if let Mutation::SetAttribute {
                name: "aria-label",
                value: AttributeValue::Text(label),
                id,
                ..
            } = edit
            {
                self.controls.insert(label, id);
            }
        }
    }

    fn render(&mut self) -> String {
        for _ in 0..8 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = pin!(self.dom.wait_for_work()).poll(&mut context);
            let edits = self.dom.render_immediate_to_vec();
            self.apply(edits.edits);
        }
        dioxus_ssr::render(&self.dom)
    }

    fn click(&mut self, label: &str) {
        let target = *self.controls.get(label).expect("visible control");
        self.dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            target,
        );
        self.render();
    }
}

#[test]
fn pausing_the_vm_supersedes_a_group_start_after_docker_is_ready() {
    let mut preview = Preview::new();
    preview.publish(ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        phase: "ready".into(),
        inventory_ready: true,
        data_directory: "/fixtures/data".into(),
        containers: vec![ContainerEntry {
            id: "aaaaaaaaaaaa".into(),
            name: "account".into(),
            project: "vmux-cloud".into(),
            state: "exited".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    preview.click(&translate_with(
        "container-start-group",
        &[("group", TranslationValue::String("vmux-cloud"))],
    ));
    assert_eq!(preview.host.commands.borrow().len(), 1);
    let label = format!("aria-label=\"{}\"", translate("container-stop"));
    let html = preview.render();
    let mut enabled = false;
    for button in html.split("<button").skip(1) {
        let Some((attributes, _)) = button.split_once('>') else {
            continue;
        };
        if !attributes.contains(&label) {
            continue;
        }
        enabled =
            !attributes.contains(" disabled=") && !attributes.trim_end().ends_with(" disabled");
        break;
    }
    assert!(enabled, "VM Pause must remain usable during group Start");
    preview.click(&translate("container-stop"));
    assert_eq!(preview.host.stops.get(), 1);
    assert!(
        preview
            .render()
            .contains(&translate("container-phase-stopping"))
    );
}

#[test]
fn the_vm_pause_control_cancels_start_before_the_host_answers() {
    let mut preview = Preview::new();
    preview.publish(ContainerUiState {
        supported: true,
        phase: "stopped".into(),
        data_directory: "/fixtures/data".into(),
        ..Default::default()
    });
    preview.address("vmux://vm/");
    preview.click(&translate("container-start"));
    assert_eq!(preview.host.starts.get(), 1);
    preview.click(&translate("container-stop"));
    assert_eq!(preview.host.stops.get(), 1);
    assert!(
        preview
            .render()
            .contains(&translate("container-phase-stopping"))
    );
}

#[test]
fn container_navigation_keeps_the_details_mounted_and_shortens_the_address() {
    let mut preview = Preview::new();
    preview.publish(ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        phase: "ready".into(),
        containers: vec![
            ContainerEntry {
                id: "aaaaaaaaaaaa".into(),
                name: "vmux-cloud-account-1".into(),
                service: "account".into(),
                project: "vmux-cloud".into(),
                state: "exited".into(),
                image: "account:dev".into(),
                ..Default::default()
            },
            ContainerEntry {
                id: "bbbbbbbbbbbb".into(),
                name: "vmux-cloud-relay-1".into(),
                service: "relay".into(),
                project: "vmux-cloud".into(),
                state: "exited".into(),
                image: "relay:dev".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    preview.click("vmux-cloud-account-1");
    let address = preview.host.addresses.borrow().last().unwrap().clone();
    assert_eq!(address.current.label, "…");
    assert_eq!(address.fixed[0].entry.label, "vmux-cloud");
    assert_eq!(address.fixed[1].entry.label, "account");
    assert_eq!(address.fixed.len(), 3);
    preview.replacements = 0;
    preview.click("vmux-cloud-relay-1");
    assert_eq!(preview.replacements, 0);
    assert!(preview.render().contains("relay:dev"));
    assert_eq!(
        preview.host.opens.borrow().last().unwrap().value,
        "vmux://vm/docker/containers/groups/vmux-cloud/containers/bbbbbbbbbbbb/info"
    );
}

#[test]
fn start_surface_keeps_the_side_sheet_and_ready_history_changes_the_overview() {
    let mut preview = Preview::new();
    let mut snapshot = ContainerUiState {
        supported: true,
        phase: "stopped".into(),
        data_directory: "/fixtures/data".into(),
        shared_directory: "/fixtures/shared".into(),
        cpus: 2,
        memory_mib: 2048,
        socket: "/fixtures/docker.sock".into(),
        containers: vec![ContainerEntry {
            id: "aaaaaaaaaaaa".into(),
            name: "account".into(),
            image: "account:dev".into(),
            state: "exited".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    preview.publish(snapshot.clone());
    let html = preview.address("vmux://vm/");
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("schema-side-sheet")
    )));
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("container-description")
    )));
    assert!(!html.contains(&translate("container-no-selection")));
    assert!(!html.contains("<input"));
    preview.click(&translate("container-start"));
    let html = preview.render();
    assert_eq!(preview.host.starts.get(), 1);
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("schema-side-sheet")
    )));
    assert!(html.contains(&translate("container-docker-starting")));
    snapshot.running = true;
    snapshot.ready = true;
    snapshot.phase = "ready".into();
    snapshot.inventory_ready = true;
    snapshot.control_revision = 1;
    preview.publish(snapshot);
    let html = preview.address("vmux://vm/docker");
    assert!(html.contains("unix:///fixtures/docker.sock"));
    assert!(!html.contains(&translate("container-cpus")));
    assert!(!html.contains(&translate("container-no-selection")));
    let html = preview.address("vmux://vm/docker/containers");
    assert!(html.contains(&translate("container-no-selection")));
    preview.click("account");
    assert!(preview.render().contains("account:dev"));
    let html = preview.address("vmux://vm/");
    assert!(html.contains("/fixtures/shared"));
    assert!(!html.contains(&translate("container-no-selection")));
}

#[test]
fn side_sheet_navigation_switches_levels_before_the_host_answers() {
    let mut preview = Preview::new();
    preview.address("vmux://vm/");
    preview.publish(ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        phase: "ready".into(),
        data_directory: "/fixtures/data".into(),
        shared_directory: "/fixtures/shared".into(),
        socket: "/fixtures/docker.sock".into(),
        containers: vec![ContainerEntry {
            id: "aaaaaaaaaaaa".into(),
            name: "account".into(),
            image: "account:dev".into(),
            state: "exited".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    preview.click(&String::from(Level::Docker));
    assert!(preview.render().contains("unix:///fixtures/docker.sock"));
    assert_eq!(
        preview.host.opens.borrow().last().unwrap().value,
        "vmux://vm/docker"
    );
    preview.click(&String::from(Level::Containers));
    assert!(
        preview
            .render()
            .contains(&translate("container-no-selection"))
    );
    preview.click("account");
    assert!(preview.render().contains("account:dev"));
    preview.click(&String::from(Level::Vm));
    let html = preview.render();
    assert!(html.contains("/fixtures/shared"));
    assert!(!html.contains(&translate("container-no-selection")));
    assert_eq!(
        preview.host.opens.borrow().last().unwrap().value,
        "vmux://vm/"
    );
}

#[test]
fn stopped_vm_keeps_container_selection_and_previews_engine_start_for_a_service() {
    let mut preview = Preview::new();
    preview.address("vmux://vm/");
    preview.publish(ContainerUiState {
        supported: true,
        phase: "stopped".into(),
        data_directory: "/fixtures/data".into(),
        inventory_ready: true,
        containers: vec![ContainerEntry {
            id: "aaaaaaaaaaaa".into(),
            name: "account".into(),
            image: "account:dev".into(),
            state: "exited".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    preview.click("account");
    let html = preview.render();
    assert!(html.contains("account:dev"));
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("container-description")
    )));
    assert_eq!(
        html.matches(&format!("aria-label=\"{}\"", translate("container-start")))
            .count(),
        1
    );
    assert!(!html.contains(&translate("container-no-selection")));
    preview.click(&translate("container-start-container"));
    assert_eq!(preview.host.starts.get(), 0);
    let commands = preview.host.commands.borrow();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].0, ["aaaaaaaaaaaa"]);
    assert_eq!(commands[0].1, ContainerChangeOperation::Start);
    drop(commands);
    let html = preview.render();
    assert!(html.contains(&translate("container-state-starting")));
    assert!(!html.contains(&format!("aria-label=\"{}\"", translate("container-start"))));
}

#[test]
fn stopped_vm_keeps_the_side_sheet_and_has_one_engine_start() {
    let mut preview = Preview::new();
    preview.address("vmux://vm/");
    let html = preview.publish(ContainerUiState {
        supported: true,
        data_directory: "/fixtures/data".into(),
        shared_directory: "/fixtures/projects".into(),
        cpus: 2,
        memory_mib: 2048,
        ..Default::default()
    });
    assert_eq!(html.matches("<input").count(), 0);
    assert!(!html.contains(&translate("container-docker-stopped")));
    assert!(!html.contains(&translate("container-no-selection")));
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("schema-side-sheet")
    )));
    let start = translate("container-start");
    assert_eq!(html.matches(&format!("aria-label=\"{start}\"")).count(), 1);
    assert!(html.contains(&format!(
        "aria-label=\"{}\"",
        translate("container-description")
    )));
    preview.click(&start);
    assert_eq!(preview.host.starts.get(), 1);
    let html = preview.render();
    assert!(html.contains(&translate("container-docker-starting")));
    assert!(!html.contains(&format!("aria-label=\"{start}\"")));
    let mut stale = ContainerUiState {
        supported: true,
        data_directory: "/fixtures/data".into(),
        ..Default::default()
    };
    let html = preview.publish(stale.clone());
    assert!(html.contains(&translate("container-docker-starting")));
    stale.control_revision = 1;
    stale.control_error = "fixture start refused".into();
    stale.error = stale.control_error.clone();
    let html = preview.publish(stale);
    assert!(html.contains("fixture start refused"));
    assert!(html.contains(&format!("aria-label=\"{start}\"")));
    assert!(!html.contains(&translate("container-docker-starting")));
}

#[test]
fn service_shutdown_is_a_page_control_and_running_settings_are_read_only() {
    let mut preview = Preview::new();
    let mut snapshot = ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        data_directory: "/fixtures/data".into(),
        shared_directory: "/fixtures/projects".into(),
        cpus: 2,
        memory_mib: 2048,
        ..Default::default()
    };
    preview.publish(snapshot.clone());
    preview.click(&translate("container-stop"));
    assert_eq!(preview.host.stops.get(), 1);
    preview.click(&translate("container-settings"));
    let html = preview.render();
    assert!(html.contains(&translate("container-settings-running")));
    assert!(html.contains(&translate("common-close")));
    assert!(!html.contains(&translate("container-save")));
    assert!(!html.contains(&translate("container-cancel")));
    snapshot.running = false;
    snapshot.ready = false;
    snapshot.control_revision = 1;
    let html = preview.publish(snapshot.clone());
    assert!(html.contains(&translate("container-save")));
    assert!(html.contains(&translate("container-cancel")));
    assert_eq!(preview.host.stops.get(), 1);
}

#[test]
fn inventory_updates_preserve_selection_without_reissuing_log_selection() {
    let mut preview = Preview::new();
    let mut snapshot = ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        data_directory: "/fixtures/data".into(),
        containers: vec![ContainerEntry {
            id: "eeeeeeeeeeee".into(),
            name: "web".into(),
            image: "nginx:alpine".into(),
            state: "running".into(),
            status: "Up 1 second".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let html = preview.publish(snapshot.clone());
    assert!(html.contains("nginx:alpine"));
    assert!(html.contains("Up 1 second"));
    assert!(!html.contains(&translate("container-no-selection")));
    snapshot.inventory_error = "fixture refresh failed".into();
    let html = preview.publish(snapshot.clone());
    assert!(html.contains("nginx:alpine"));
    preview.click("web");
    let opens = preview.host.opens.borrow();
    assert_eq!(
        opens.last().unwrap().value,
        "vmux://vm/docker/containers/eeeeeeeeeeee/info"
    );
    assert_eq!(opens.last().unwrap().open, Some(OpenTarget::InPlace));
    drop(opens);
    assert!(preview.render().contains("Up 1 second"));
    snapshot.inventory_error.clear();
    let addresses = preview.host.addresses.borrow();
    let address = addresses.last().unwrap();
    assert_eq!(address.current.label, "…");
    assert_eq!(address.fixed[0].entry.label, "web");
    assert_eq!(address.fixed[1].entry.label_key, "container-info");
    assert_eq!(
        address.fixed[1]
            .options
            .iter()
            .map(|option| option.intent.clone())
            .collect::<Vec<_>>(),
        [
            Some(AddressIntent::Section { id: "info".into() }),
            Some(AddressIntent::Section { id: "logs".into() }),
        ]
    );
    drop(addresses);
    let requests = preview.host.inspections.borrow().len();
    snapshot.containers[0].status = "Up 2 seconds".into();
    snapshot.container_logs_ready = true;
    snapshot.log_id = "eeeeeeeeeeee".into();
    snapshot.container_logs = "new log output".into();
    let html = preview.publish(snapshot.clone());
    assert!(html.contains("Up 2 seconds"));
    assert_eq!(preview.host.inspections.borrow().len(), requests);
    assert_eq!(
        preview.host.inspections.borrow().last().unwrap().id,
        "eeeeeeeeeeee"
    );
    let vm_stop = format!("aria-label=\"{}\"", translate("container-stop"));
    let (sheet, details) = html.split_once("</aside>").expect("the side sheet");
    assert!(sheet.contains(&vm_stop));
    assert!(!details.contains(&vm_stop));
    assert!(details.contains(&format!(
        "aria-label=\"{}\"",
        translate("container-stop-container")
    )));
    preview.click(&translate("container-stop-container"));
    let commands = preview.host.commands.borrow();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].0, ["eeeeeeeeeeee"]);
    assert_eq!(commands[0].1, ContainerChangeOperation::Stop);
    drop(commands);
    assert_eq!(preview.host.stops.get(), 0);
    let html = preview.render();
    assert!(html.contains(&translate("container-phase-stopping")));
    snapshot.control_revision = 1;
    snapshot.engine_revision = 1;
    snapshot.inventory_error = "fixture refresh failed".into();
    let html = preview.publish(snapshot.clone());
    assert!(html.contains("fixture refresh failed"));
    assert!(!html.contains(&translate("container-phase-stopping")));
    preview.click(&translate("container-stop"));
    assert_eq!(preview.host.stops.get(), 1);
    assert_eq!(preview.host.commands.borrow().len(), 1);
    assert!(
        preview
            .render()
            .contains(&translate("container-phase-stopping"))
    );
    snapshot.control_revision = 2;
    snapshot.control_error = "fixture stop refused".into();
    snapshot.error = snapshot.control_error.clone();
    let html = preview.publish(snapshot);
    assert!(html.contains("fixture stop refused"));
    assert!(!html.contains(&translate("container-phase-stopping")));
}

#[test]
fn group_start_keeps_its_scope_and_finishes_after_a_member_exits() {
    let mut preview = Preview::new();
    let mut snapshot = ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        data_directory: "/fixtures/data".into(),
        containers: vec![
            ContainerEntry {
                id: "aaaaaaaaaaaa".into(),
                name: "account".into(),
                project: "vmux-cloud".into(),
                state: "exited".into(),
                ..Default::default()
            },
            ContainerEntry {
                id: "bbbbbbbbbbbb".into(),
                name: "postgres".into(),
                project: "vmux-cloud".into(),
                state: "exited".into(),
                ..Default::default()
            },
            ContainerEntry {
                id: "cccccccccccc".into(),
                name: "unrelated".into(),
                project: "other".into(),
                state: "exited".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    preview.publish(snapshot.clone());
    let start = translate_with(
        "container-start-group",
        &[("group", TranslationValue::String("vmux-cloud"))],
    );
    preview.click(&start);
    let requests = preview.host.commands.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, ["aaaaaaaaaaaa", "bbbbbbbbbbbb"]);
    assert_eq!(requests[0].1, ContainerChangeOperation::Start);
    drop(requests);
    assert_eq!(preview.host.starts.get(), 0);
    assert!(
        preview
            .render()
            .contains(&translate("container-state-starting"))
    );
    snapshot.control_revision = 1;
    snapshot.engine_revision = 1;
    let html = preview.publish(snapshot.clone());
    assert!(html.contains(&translate("container-state-starting")));
    snapshot.inventory_revision = 1;
    snapshot.containers[0].status = "Exited (101) just now".into();
    snapshot.containers[1].state = "running".into();
    let html = preview.publish(snapshot.clone());
    assert!(!html.contains(&translate("container-state-starting")));
    assert!(html.contains(&translate("container-start-all")));
    preview.click("account");
    assert!(preview.render().contains("Exited (101) just now"));
    preview.click(&translate("container-start-container"));
    assert_eq!(preview.host.commands.borrow().len(), 2);
}

#[test]
fn engine_transitions_keep_the_side_sheet_while_the_start_surface_changes() {
    let mut preview = Preview::new();
    preview.address("vmux://vm/");
    let mut state = ContainerUiState {
        supported: true,
        data_directory: "/fixtures/data".into(),
        shared_directory: "/fixtures/shared".into(),
        cpus: 2,
        memory_mib: 2048,
        ..Default::default()
    };
    let toggle = translate("schema-side-sheet");
    for (running, ready, starting, stopping) in [
        (false, false, false, false),
        (true, false, true, false),
        (true, true, false, false),
        (true, true, false, true),
        (false, false, false, false),
    ] {
        state.running = running;
        state.ready = ready;
        state.starting = starting;
        state.stopping = stopping;
        let html = preview.publish(state.clone());
        assert!(html.contains(&format!("aria-label=\"{toggle}\"")));
        if ready && !stopping {
            assert!(html.contains("/fixtures/shared"));
        } else {
            assert!(html.contains(&format!(
                "aria-label=\"{}\"",
                translate("container-description")
            )));
        }
        assert!(!html.contains(&translate("container-no-selection")));
    }
    preview.click(&toggle);
    assert!(preview.sidebar_blocked);
    preview.click(&toggle);
    assert!(!preview.sidebar_blocked);
    assert_eq!(
        preview
            .host
            .listeners
            .borrow()
            .iter()
            .filter(|(id, _)| id == ContainerUiState::id())
            .count(),
        1
    );
}

#[test]
fn container_logs_panel_renders_collection_toolbar_and_stream_log_viewer() {
    let mut preview = Preview::new();
    preview.publish(ContainerUiState {
        supported: true,
        running: true,
        ready: true,
        inventory_ready: true,
        phase: "ready".into(),
        data_directory: "/fixtures/data".into(),
        containers: vec![ContainerEntry {
            id: "aaaaaaaaaaaa".into(),
            name: "api".into(),
            image: "api:dev".into(),
            state: "running".into(),
            ..Default::default()
        }],
        log_id: "aaaaaaaaaaaa".into(),
        container_logs_ready: true,
        container_logs: "INFO server booted\nERROR database timeout\n".into(),
        ..Default::default()
    });
    let html = preview.address("vmux://vm/docker/containers/aaaaaaaaaaaa/logs");
    assert!(html.contains("data-vmux-collection-toolbar"), "{html}");
    assert!(html.contains("data-vmux-stream-log-viewer"), "{html}");
    assert!(html.contains("role=\"log\""), "{html}");
    assert!(html.contains("server booted"), "{html}");
    assert!(html.contains("database timeout"), "{html}");
}

#[test]
fn container_page_bridges_hydration_hosted_session_and_ui_state() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        VmuxEcsPlugin,
        UiIpcPlugin,
        ManifestPlugin::new(AppFeature::MANIFEST),
        JobsPlugin,
        ContainerPlugin::default(),
        ContainerPagePlugin,
    ));

    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: "vmux://start/".into(),
            title: "Start".into(),
            ..Default::default()
        },
    ));
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<ContainerPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Dormant
    );

    let page = app
        .world_mut()
        .spawn((
            HostsPage,
            PageMetadata {
                url: "vmux://vm/docker/containers".into(),
                title: "Containers".into(),
                ..Default::default()
            },
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
        ))
        .id();
    app.update();
    app.update();

    assert_eq!(
        app.world_mut()
            .query::<&PageHydration<ContainerPlugin>>()
            .single(app.world())
            .unwrap()
            .state,
        PageHydrationState::Active
    );
    assert!(
        app.world()
            .get::<UiState<ContainerUiState>>(page)
            .and_then(|state| state.retained.as_ref())
            .is_some()
    );
}
