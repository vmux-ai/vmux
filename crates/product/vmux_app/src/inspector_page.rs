use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_api::inspect::{AgentPromptKind, EcsSection, InspectorView, MutationActor, TraceBoundary};
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_inspector::ui::{Callbacks, Page};
use vmux_inspector::{InspectorPlugin, Session, Snapshot};
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::ThemeUiState;

use action_bridge::ActionEventBridgePlugin;
use bridge::InspectorEventBridgePlugin;
use contract::{
    InspectorAgentActionRequest, InspectorEntitiesLoadMoreRequest, InspectorFilterRequest,
    InspectorMutateComponentRequest, InspectorMutationUnlockRequest, InspectorOpenSourceRequest,
    InspectorRefreshRequest, InspectorRollbackMutationRequest, InspectorSelectEntityRequest,
    InspectorSelectPluginRequest, InspectorSelectResourceRequest, InspectorSelectRuntimeRequest,
    InspectorSelectSectionRequest, InspectorSelectTraceRequest, InspectorSelectViewRequest,
    InspectorSnapshotCaptureRequest, InspectorSnapshotDeleteRequest, InspectorSnapshotDiffRequest,
    InspectorSnapshotPinRequest, InspectorToggleSidebarRequest, InspectorTraceClearRequest,
    InspectorTraceFilterRequest, InspectorTraceLoadMoreRequest, InspectorTraceStreamFollowRequest,
    InspectorTraceStreamLevelRequest, InspectorTraceStreamModeRequest, InspectorTraceToggleRequest,
    InspectorUiState,
};
use trace_bridge::TraceEventBridgePlugin;

mod action_bridge;
mod bridge;
mod contract;
mod trace_bridge;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "debug",
    component = InspectorPageView,
    states = [
        PageAddressUiState,
        ThemeUiState,
        InspectorUiState
    ],
    subtree
)]
pub(crate) struct InspectorPage;

pub(crate) struct InspectorPagePlugin;

impl Plugin for InspectorPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            InspectorPage::plugin(),
            HostedUiPlugin::<Session>::new(InspectorPage::manifest()),
            PageHydrationPlugin::<InspectorPlugin>::from((
                InspectorPage::manifest().url,
                InspectorPage::manifest().owns_subtree,
            )),
            InspectorEventBridgePlugin,
            ActionEventBridgePlugin,
            TraceEventBridgePlugin,
        ));
    }
}

#[component]
fn InspectorPageView() -> Element {
    let binding = use_ui_state::<InspectorUiState>();
    let current = (binding.state)();
    let address = current.address.clone();
    let snapshot = Snapshot::from(&current);
    let callbacks = Callbacks {
        on_select_view: EventHandler::new(move |view: InspectorView| {
            let _ = send(&InspectorSelectViewRequest { view });
        }),
        on_select_section: EventHandler::new(move |section: EcsSection| {
            let _ = send(&InspectorSelectSectionRequest { section });
        }),
        on_filter: EventHandler::new(
            move |(search, component_filter, plugin_owner, offset): (
                String,
                String,
                String,
                u32,
            )| {
                let _ = send(&InspectorFilterRequest {
                    search,
                    component_filter,
                    plugin_owner,
                    offset,
                });
            },
        ),
        on_select_plugin: EventHandler::new(move |plugin_id: Option<String>| {
            let _ = send(&InspectorSelectPluginRequest { plugin_id });
        }),
        on_select_entity: EventHandler::new(move |entity: Option<u64>| {
            let _ = send(&InspectorSelectEntityRequest { entity });
        }),
        on_select_resource: EventHandler::new(move |resource_name: Option<String>| {
            let _ = send(&InspectorSelectResourceRequest { resource_name });
        }),
        on_refresh: EventHandler::new(move |force: bool| {
            let _ = send(&InspectorRefreshRequest { force });
        }),
        on_snapshot_capture: EventHandler::new(move |label: String| {
            let _ = send(&InspectorSnapshotCaptureRequest { label });
        }),
        on_snapshot_delete: EventHandler::new(move |id: String| {
            let _ = send(&InspectorSnapshotDeleteRequest { id });
        }),
        on_snapshot_pin: EventHandler::new(move |(id, pinned): (String, bool)| {
            let _ = send(&InspectorSnapshotPinRequest { id, pinned });
        }),
        on_snapshot_diff: EventHandler::new(
            move |(before_id, after_id, live): (String, Option<String>, bool)| {
                let _ = send(&InspectorSnapshotDiffRequest {
                    before_id,
                    after_id,
                    live,
                });
            },
        ),
        on_open_source: EventHandler::new(move |(file, line): (String, Option<u32>)| {
            let _ = send(&InspectorOpenSourceRequest { file, line });
        }),
        on_prompt: EventHandler::new(move |(kind, target_label): (AgentPromptKind, String)| {
            let _ = send(&InspectorAgentActionRequest { kind, target_label });
        }),
        on_select_runtime: EventHandler::new(move |runtime_id: String| {
            let _ = send(&InspectorSelectRuntimeRequest { runtime_id });
        }),
        on_trace_toggle: EventHandler::new(move |recording: bool| {
            let _ = send(&InspectorTraceToggleRequest { recording });
        }),
        on_trace_clear: EventHandler::new(move |()| {
            let _ = send(&InspectorTraceClearRequest);
        }),
        on_trace_filter: EventHandler::new(
            move |(boundary, search, entity, from_seq, to_seq): (
                Option<TraceBoundary>,
                String,
                Option<u64>,
                Option<u64>,
                Option<u64>,
            )| {
                let _ = send(&InspectorTraceFilterRequest {
                    boundary,
                    search,
                    entity,
                    from_seq,
                    to_seq,
                });
            },
        ),
        on_select_trace: EventHandler::new(move |sequence: Option<u64>| {
            let _ = send(&InspectorSelectTraceRequest { sequence });
        }),
        on_trace_load_more: EventHandler::new(move |()| {
            let _ = send(&InspectorTraceLoadMoreRequest);
        }),
        on_toggle_sidebar: EventHandler::new(move |open: bool| {
            let _ = send(&InspectorToggleSidebarRequest { open });
        }),
        on_trace_stream_mode: EventHandler::new(move |stream_mode: bool| {
            let _ = send(&InspectorTraceStreamModeRequest { stream_mode });
        }),
        on_trace_stream_follow: EventHandler::new(move |follow_tail: bool| {
            let _ = send(&InspectorTraceStreamFollowRequest { follow_tail });
        }),
        on_trace_stream_level: EventHandler::new(move |level_bit: u8| {
            let _ = send(&InspectorTraceStreamLevelRequest { level_bit });
        }),
        on_entities_load_more: EventHandler::new(move |()| {
            let _ = send(&InspectorEntitiesLoadMoreRequest);
        }),
        on_mutation_unlock: EventHandler::new(move |unlocked: bool| {
            let _ = send(&InspectorMutationUnlockRequest { unlocked });
        }),
        on_mutate_component: EventHandler::new(
            move |(entity, component_name, field_path, new_value_json, actor): (
                u64,
                String,
                String,
                String,
                MutationActor,
            )| {
                let _ = send(&InspectorMutateComponentRequest {
                    entity,
                    component_name,
                    field_path,
                    new_value_json,
                    actor,
                });
            },
        ),
        on_rollback_mutation: EventHandler::new(
            move |(mutation_id, actor): (String, MutationActor)| {
                let _ = send(&InspectorRollbackMutationRequest { mutation_id, actor });
            },
        ),
    };

    rsx! {
        Page {
            state: snapshot,
            header_prefix: Some(rsx! { PageBreadcrumbs { state: address } }),
            callbacks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_contract::NewTabRequest;
    use vmux_ecs::page::HostsPage;
    use vmux_ecs::{
        PageHydration, PageHydrationState, PageMetadata, UiEvent, UiIpcEpoch, UiIpcGeneration,
        UiIpcNavigationRevision, UiIpcPlugin, UiState,
    };
    use vmux_inspect::{InspectProbePlugin, Watchers};
    use vmux_job::JobsPlugin;
    use vmux_manifest::manifest::ManifestPlugin;

    use crate::plugin::{Feature as AppFeature, VmuxEcsPlugin};

    #[test]
    fn debug_route_parses_unified_hub_paths() {
        assert_eq!(
            contract::DebugRoute::from("vmux://debug/").view,
            InspectorView::Plugins
        );
        assert_eq!(
            contract::DebugRoute::from("vmux://debug/plugins").view,
            InspectorView::Plugins
        );
        assert_eq!(
            contract::DebugRoute::from("vmux://debug/ecs").view,
            InspectorView::Ecs
        );
        assert_eq!(
            contract::DebugRoute::from("vmux://debug/snapshots").view,
            InspectorView::Snapshots
        );
        assert_eq!(
            contract::DebugRoute::from("vmux://debug/timeline").view,
            InspectorView::Timeline
        );
    }

    #[test]
    fn inspector_page_bridges_ui_events_hydration_and_session_tabs() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            VmuxEcsPlugin,
            UiIpcPlugin,
            ManifestPlugin::new(AppFeature::MANIFEST),
            JobsPlugin,
            InspectProbePlugin,
            InspectorPlugin,
            InspectorPagePlugin,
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
                .query::<&PageHydration<InspectorPlugin>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Dormant
        );
        assert_eq!(
            app.world_mut()
                .query::<&Watchers>()
                .single(app.world())
                .unwrap()
                .count,
            0
        );

        let page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: "vmux://debug/ecs".into(),
                    title: "Debug".into(),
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
                .query::<&PageHydration<InspectorPlugin>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Active
        );
        let projected = app
            .world()
            .get::<UiState<InspectorUiState>>(page)
            .and_then(|state| state.retained.as_ref())
            .expect("projected InspectorUiState");
        assert_eq!(projected.view, InspectorView::Ecs);
        assert_eq!(projected.address.url, "vmux://debug/ecs");

        app.world_mut().trigger(UiEvent {
            page,
            payload: InspectorAgentActionRequest {
                kind: AgentPromptKind::Explain,
                target_label: "Layout".into(),
            },
        });
        app.update();
        app.update();

        let tabs: Vec<NewTabRequest> = app
            .world_mut()
            .resource_mut::<Messages<NewTabRequest>>()
            .drain()
            .collect();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].url, "vmux://sessions/");
        assert!(
            tabs[0]
                .pending_prompt
                .as_deref()
                .unwrap_or_default()
                .contains("Layout")
        );
    }
}
