use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_api::BinEvent;
use vmux_api::inspect::{AgentPromptKind, InspectorView};
use vmux_api::protocol::{AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{
    PageMetadata, PageOpenRequest, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiState,
};
use vmux_inspect::{InspectProbePlugin, InspectWatchers};
use vmux_job::JobsPlugin;
use vmux_layout::NewTabRequest;
use vmux_tool::ToolQueryRequest;

use crate::{
    DebugRoute, InspectorAgentActionRequest, InspectorMutateComponentRequest,
    InspectorMutationUnlockRequest, InspectorOpenSourceRequest, InspectorPlugin,
    InspectorRollbackMutationRequest, InspectorSnapshotCaptureRequest,
    InspectorSnapshotDiffRequest, InspectorUiState,
};

use super::InspectorSession;

fn build_inspector_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_ecs::PrimitivesPlugin,
        vmux_ecs::OperationPlugin,
        JobsPlugin,
        InspectProbePlugin,
        InspectorPlugin,
    ));
    app.finish();
    app.cleanup();
    #[cfg(not(ui))]
    app.world_mut().spawn(vmux_api::UiEventPermissions {
        url: "vmux://debug/",
        owns_subtree: true,
        permissions: &["InspectorUiState"],
    });
    app
}

#[test]
fn debug_route_parses_unified_hub_paths() {
    assert_eq!(
        DebugRoute::from_url("vmux://debug/").view,
        InspectorView::Plugins
    );
    assert_eq!(
        DebugRoute::from_url("vmux://debug/plugins").view,
        InspectorView::Plugins
    );
    assert_eq!(
        DebugRoute::from_url("vmux://debug/ecs").view,
        InspectorView::Ecs
    );
    assert_eq!(
        DebugRoute::from_url("vmux://debug/snapshots").view,
        InspectorView::Snapshots
    );
    assert_eq!(
        DebugRoute::from_url("vmux://debug/timeline").view,
        InspectorView::Timeline
    );
}

#[test]
fn watcher_refcount_tracks_page_lifetime_and_projects_state() {
    let mut app = build_inspector_app();
    assert!(!app.world().resource::<InspectWatchers>().is_active());

    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "vmux://debug/ecs".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            InspectorSession::default(),
        ))
        .id();
    app.update();

    assert!(app.world().resource::<InspectWatchers>().is_active());
    let state = app
        .world()
        .get::<UiState<InspectorUiState>>(page)
        .and_then(UiState::current)
        .cloned()
        .expect("inspector state should project when page is open");
    assert_eq!(state.view, InspectorView::Ecs);
    assert!(!state.runtimes.is_empty());

    app.world_mut().despawn(page);
    app.update();
    assert!(!app.world().resource::<InspectWatchers>().is_active());
}

#[test]
fn open_source_and_agent_actions_emit_expected_requests() {
    let mut app = build_inspector_app();
    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "vmux://debug/plugins".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            InspectorSession::default(),
        ))
        .id();
    app.update();

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorOpenSourceRequest {
            file: "crates/sdk/vmux_inspect/src/lib.rs".to_string(),
            line: Some(12),
        },
    });
    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorAgentActionRequest {
            kind: AgentPromptKind::Explain,
            target_label: "Layout".to_string(),
        },
    });
    app.update();

    let opens: Vec<PageOpenRequest> = app
        .world_mut()
        .resource_mut::<bevy::ecs::message::Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].url.starts_with("file://"));
    assert!(opens[0].url.ends_with("#L12"));

    let tabs: Vec<NewTabRequest> = app
        .world_mut()
        .resource_mut::<bevy::ecs::message::Messages<NewTabRequest>>()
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

#[test]
fn snapshot_capture_and_tool_queries_work_through_shared_contracts() {
    let mut app = build_inspector_app();
    let page = app.world_mut().spawn(InspectorSession::default()).id();
    app.update();

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorSnapshotCaptureRequest {
            label: "baseline".to_string(),
        },
    });
    app.update();

    let snap_id = app
        .world()
        .get::<InspectorSession>(page)
        .unwrap()
        .snapshots
        .first()
        .expect("captured snapshot should appear")
        .id
        .clone();

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorSnapshotDiffRequest {
            before_id: snap_id.clone(),
            after_id: None,
            live: true,
        },
    });
    app.update();

    #[vmux_api::agent]
    struct AgentInspectGraph;

    let request_id = AgentRequestId::new();
    app.world_mut().write_message(ToolQueryRequest {
        request_id,
        query: AgentRequest::encode(&AgentInspectGraph).expect("encode"),
    });
    app.update();

    let responses: Vec<ServiceRequest> = app
        .world_mut()
        .resource_mut::<bevy::ecs::message::Messages<ServiceRequest>>()
        .drain()
        .collect();
    assert!(responses.iter().any(|req| matches!(
        &req.0,
        ClientMessage::AgentQueryResult(result)
            if result.request_id == request_id && !result.is_error && result.content.contains("plugins")
    )));
    assert_eq!(AgentInspectGraph::NAME, "agent_inspect_graph");
}

#[test]
fn modify_plugin_handoff_packages_vmx222_guardrails_and_host_mutation_works() {
    let mut app = build_inspector_app();
    let page = app.world_mut().spawn(InspectorSession::default()).id();
    app.update();

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorAgentActionRequest {
            kind: AgentPromptKind::ModifyPlugin,
            target_label: "InspectorPlugin".to_string(),
        },
    });
    app.update();
    let tabs: Vec<NewTabRequest> = app
        .world_mut()
        .resource_mut::<bevy::ecs::message::Messages<NewTabRequest>>()
        .drain()
        .collect();
    assert_eq!(tabs.len(), 1);
    let prompt = tabs[0].pending_prompt.as_deref().unwrap_or_default();
    assert!(prompt.contains("VMX-222"));
    assert!(prompt.contains("worktree"));
    assert!(prompt.contains("approval"));
    assert!(prompt.contains("rollback"));

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorMutationUnlockRequest { unlocked: true },
    });
    app.update();
    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .mutation_unlocked
    );

    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorMutateComponentRequest {
            entity: page.to_bits(),
            component_name: "NonExistent".to_string(),
            field_path: String::new(),
            new_value_json: "{}".to_string(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.world_mut().trigger(UiInput {
        webview: page,
        payload: InspectorRollbackMutationRequest {
            mutation_id: "mut-missing".to_string(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.update();
    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .status_error
            .is_some()
    );
}
