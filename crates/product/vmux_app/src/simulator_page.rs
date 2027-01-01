use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bridge::SimulatorEventBridgePlugin;
use contract::{
    SimulatorClipboardCopyRequest, SimulatorClipboardCutRequest, SimulatorClipboardPasteRequest,
    SimulatorClipboardSelectAllRequest, SimulatorInputHardwareButtonRequest,
    SimulatorInputKeyRequest, SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest,
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorRecordToggleRequest, SimulatorSaveBaselineRequest, SimulatorSoftwareKeyboard,
    SimulatorToggleLogsRequest, SimulatorTouch, SimulatorUiState, SimulatorVisualDiffRequest,
};
use dioxus::prelude::*;
use media_bridge::SimulatorMediaBridgePlugin;
use vmux_api::address::PageAddressUiState;
use vmux_contract::layout::{StackSelectionBridgePlugin, StackSelectionSet};
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_simulator::ui::{Callbacks, Page};
use vmux_simulator::{
    ClipboardOperation, HardwareButton, KeyModifiers, Route, Session, SimulatorFocusSet,
    SimulatorPlugin, Snapshot, Touch,
};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::ThemeUiState;

mod bridge;
mod contract;
mod media_bridge;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "simulator",
    component = SimulatorPageView,
    states = [
        PageAddressUiState,
        ThemeUiState,
        SimulatorUiState
    ],
    subtree,
    takes = PageMetadata
)]
pub(crate) struct SimulatorPage;

pub(crate) struct SimulatorPagePlugin;

impl Plugin for SimulatorPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SimulatorPage::plugin(),
            HostedUiPlugin::<Session>::new(SimulatorPage::manifest()),
            PageHydrationPlugin::<SimulatorPlugin>::from((
                SimulatorPage::manifest().url,
                SimulatorPage::manifest().owns_subtree,
            )),
            StackSelectionBridgePlugin::<Session, SimulatorPlugin>::default(),
            SimulatorEventBridgePlugin,
            SimulatorMediaBridgePlugin,
        ))
        .configure_sets(PreUpdate, StackSelectionSet.in_set(SimulatorFocusSet))
        .configure_sets(Update, StackSelectionSet.in_set(SimulatorFocusSet));
    }
}

#[component]
fn SimulatorPageView() -> Element {
    let ready = use_ui_state::<SimulatorUiState>().state;
    let route = try_consume_context::<PageMetadata>()
        .and_then(|metadata| Route::try_from(metadata.url.as_str()).ok());
    let announced = ready();
    let callbacks = Callbacks {
        on_touch: EventHandler::new(move |touch: Touch| {
            let _ = send(&SimulatorTouch {
                phase: touch.phase,
                x: touch.x,
                y: touch.y,
            });
        }),
        on_input_text: EventHandler::new(move |text: String| {
            let _ = send(&SimulatorInputTextRequest { text });
        }),
        on_input_key: EventHandler::new(move |code: u16| {
            let _ = send(&SimulatorInputKeyRequest { code });
        }),
        on_input_modified_key: EventHandler::new(move |(code, modifiers): (u16, KeyModifiers)| {
            let _ = send(&SimulatorInputModifiedKeyRequest { code, modifiers });
        }),
        on_hardware_button: EventHandler::new(move |button: HardwareButton| {
            let _ = send(&SimulatorInputHardwareButtonRequest { button });
        }),
        on_clipboard: EventHandler::new(move |operation: ClipboardOperation| match operation {
            ClipboardOperation::Copy => {
                let _ = send(&SimulatorClipboardCopyRequest);
            }
            ClipboardOperation::Cut => {
                let _ = send(&SimulatorClipboardCutRequest);
            }
            ClipboardOperation::Paste => {
                let _ = send(&SimulatorClipboardPasteRequest);
            }
            ClipboardOperation::SelectAll => {
                let _ = send(&SimulatorClipboardSelectAllRequest);
            }
        }),
        on_software_keyboard: EventHandler::new(move |()| {
            let _ = send(&SimulatorSoftwareKeyboard);
        }),
        on_record_toggle: EventHandler::new(move |()| {
            let _ = send(&SimulatorRecordToggleRequest);
        }),
        on_save_baseline: EventHandler::new(move |()| {
            let _ = send(&SimulatorSaveBaselineRequest);
        }),
        on_visual_diff: EventHandler::new(move |()| {
            let _ = send(&SimulatorVisualDiffRequest);
        }),
        on_toggle_logs: EventHandler::new(move |()| {
            let _ = send(&SimulatorToggleLogsRequest);
        }),
        on_logs_filter: EventHandler::new(move |query: String| {
            let _ = send(&SimulatorLogsFilterRequest { query });
        }),
        on_logs_refresh: EventHandler::new(move |()| {
            let _ = send(&SimulatorLogsRefreshRequest);
        }),
        on_logs_clear: EventHandler::new(move |()| {
            let _ = send(&SimulatorLogsClearRequest);
        }),
    };

    rsx! {
        Page {
            state: Snapshot::from(&announced),
            route,
            callbacks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::On;
    use vmux_ecs::page::{HostsPage, PageReady};
    use vmux_ecs::{
        PageHydration, PageHydrationState, UiEmitEvent, UiIpcEpoch, UiIpcGeneration,
        UiIpcNavigationRevision, UiIpcPlugin, UiIpcReady, UiReceiveRaw, UiState,
    };
    use vmux_job::JobsPlugin;
    use vmux_manifest::manifest::ManifestPlugin;
    use vmux_tool::{Catalog, CatalogQuery, ToolRegistryPlugin};

    use crate::plugin::{Feature as AppFeature, VmuxEcsPlugin};

    #[test]
    fn simulator_page_bridges_ui_ipc_events_and_projects_state() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            VmuxEcsPlugin,
            UiIpcPlugin,
            ManifestPlugin::new(AppFeature::MANIFEST),
            JobsPlugin,
            SimulatorPlugin {
                stream_origin: Some("vmux://simulator".into()),
                ..Default::default()
            },
            SimulatorPagePlugin,
        ))
        .add_observer(|trigger: On<UiEmitEvent>| {
            trigger.event().receipt.mark_delivered();
        });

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
                .query::<&PageHydration<SimulatorPlugin>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Dormant
        );

        let page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageReady,
                UiIpcReady,
                PageMetadata {
                    url: "vmux://simulator/".into(),
                    title: "Simulator".into(),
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
                .query::<&PageHydration<SimulatorPlugin>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Active
        );

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "vmux://simulator/",
            (1, 1, 1),
            &SimulatorToggleLogsRequest,
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "vmux://simulator/",
            (1, 1, 1),
            &SimulatorLogsFilterRequest {
                query: "ipc".to_string(),
            },
        ));
        app.update();
        app.update();

        let state = app
            .world()
            .get::<UiState<SimulatorUiState>>(page)
            .and_then(|state| state.retained.as_ref())
            .expect("projected SimulatorUiState");
        assert!(state.logs_open);
        assert_eq!(state.logs_filter, "ipc");
    }

    #[test]
    fn app_manifest_registers_all_simulator_tools() {
        let mut app = App::new();
        app.add_plugins((
            ToolRegistryPlugin,
            ManifestPlugin::new(AppFeature::MANIFEST),
            SimulatorPlugin {
                runtime: false,
                tools: true,
                stream_origin: None,
            },
        ));
        app.update();
        let request = app.world_mut().spawn(CatalogQuery).id();
        app.update();
        let names: Vec<String> = app
            .world_mut()
            .entity_mut(request)
            .take::<Catalog>()
            .unwrap()
            .0
            .into_iter()
            .map(|definition| definition.name)
            .filter(|name| name.starts_with("simulator_"))
            .collect();
        assert_eq!(
            names,
            [
                "simulator_screenshot",
                "simulator_tap",
                "simulator_swipe",
                "simulator_type",
                "simulator_key",
                "simulator_button",
                "simulator_record_video",
                "simulator_visual_diff",
                "simulator_console_logs",
                "simulator_ui_config",
            ]
        );
    }
}
