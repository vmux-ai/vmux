#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::BinEvent;
use vmux_api::inspect::{
    AgentPromptKind, ConnectionStatus, EntitySummaryRow, InspectorView, PluginGraphSnapshot,
    PostMortemSnapshot, RuntimeKind, RuntimeTargetRow, SnapshotComponentEntry, SnapshotData,
    SnapshotDiff, SnapshotEntityEntry, SnapshotResourceEntry, TracePage,
};
#[cfg(unix)]
use vmux_api::inspect::{
    EntityDetail, InspectRemoteRequest, InspectRemoteResponse, WorldPage, WorldSummary,
};
use vmux_api::protocol::{AgentPayload, AgentRequest, AgentRequestId, ClientMessage};
use vmux_contract::NewTabRequest;
use vmux_ecs::{
    PageMetadata, PageOpenRequest, UiEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiState,
};
use vmux_inspect::{
    InspectProbePlugin, InspectWatchers, PostMortemArchive, SnapshotRecord, TraceSession,
};
use vmux_job::JobsPlugin;
use vmux_test::{TestCorePlugins, TestDriver, TestTempDir};
use vmux_tool::ToolQueryRequest;
use vmux_transport::ServiceRequest;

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
        bevy_app::TaskPoolPlugin::default(),
        TestCorePlugins,
        vmux_feature::RegistryPlugin,
        JobsPlugin,
        InspectProbePlugin,
        InspectorPlugin,
    ));
    app.finish();
    app.cleanup();
    #[cfg(not(feature = "ui"))]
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
    assert!(
        !(app
            .world_mut()
            .query::<&InspectWatchers>()
            .single(app.world())
            .unwrap()
            .count
            > 0)
    );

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

    assert!(
        app.world_mut()
            .query::<&InspectWatchers>()
            .single(app.world())
            .unwrap()
            .count
            > 0
    );
    let state = app
        .world()
        .get::<UiState<InspectorUiState>>(page)
        .and_then(|state| state.retained.as_ref())
        .cloned()
        .expect("inspector state should project when page is open");
    assert_eq!(state.view, InspectorView::Ecs);
    assert!(!state.runtimes.is_empty());

    app.world_mut().despawn(page);
    app.update();
    assert!(
        !(app
            .world_mut()
            .query::<&InspectWatchers>()
            .single(app.world())
            .unwrap()
            .count
            > 0)
    );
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

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorOpenSourceRequest {
            file: "crates/sdk/vmux_inspect/src/lib.rs".to_string(),
            line: Some(12),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorAgentActionRequest {
            kind: AgentPromptKind::Explain,
            target_label: "Layout".to_string(),
        },
    });
    app.update();

    let opens = TestDriver(&mut app).drain_messages::<PageOpenRequest>();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].url.starts_with("file://"));
    assert!(opens[0].url.ends_with("#L12"));

    let tabs = TestDriver(&mut app).drain_messages::<NewTabRequest>();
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

    app.world_mut().trigger(UiEvent {
        page,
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

    app.world_mut().trigger(UiEvent {
        page,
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
        query: AgentRequest::try_from(AgentPayload(&AgentInspectGraph)).expect("encode"),
    });
    app.update();

    let responses = TestDriver(&mut app).drain_messages::<ServiceRequest>();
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

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorAgentActionRequest {
            kind: AgentPromptKind::ModifyPlugin,
            target_label: "InspectorPlugin".to_string(),
        },
    });
    app.update();
    let tabs = TestDriver(&mut app).drain_messages::<NewTabRequest>();
    assert_eq!(tabs.len(), 1);
    let prompt = tabs[0].pending_prompt.as_deref().unwrap_or_default();
    assert!(prompt.contains("VMX-222"));
    assert!(prompt.contains("worktree"));
    assert!(prompt.contains("approval"));
    assert!(prompt.contains("rollback"));

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorMutationUnlockRequest { unlocked: true },
    });
    app.update();
    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .mutation_unlocked
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorMutateComponentRequest {
            entity: page.to_bits(),
            component_name: "NonExistent".to_string(),
            field_path: String::new(),
            new_value_json: "{}".to_string(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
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

#[test]
fn offline_snapshot_clears_stale_state_projects_details_and_blocks_local_writes() {
    let mut app = build_inspector_app();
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

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorMutationUnlockRequest { unlocked: true },
    });
    app.update();
    {
        let mut session = app.world_mut().get_mut::<InspectorSession>(page).unwrap();
        session.selected_entity = Some(999);
        session.selected_resource = Some("StaleRes".into());
        session.compare_before = Some("snap-a".into());
        session.compare_after = Some("snap-b".into());
        session.diff = Some(SnapshotDiff::default());
    }

    let dir = TestTempDir::new("vmux-inspector-offline").unwrap();
    let path = dir.join("cli.snapshot.bin");
    let archive = PostMortemArchive(PostMortemSnapshot {
        runtime: RuntimeTargetRow {
            id: "cli-42".into(),
            kind: RuntimeKind::Cli,
            label: "CLI".into(),
            target_profile: "cli".into(),
            sdk_revision: "0.0.35".into(),
            pid: 42,
            status: ConnectionStatus::OfflineSnapshot,
            read_only: true,
        },
        graph: PluginGraphSnapshot::default(),
        snapshot: SnapshotData {
            id: "snap-offline".into(),
            trace_sequence: 3,
            entities: vec![SnapshotEntityEntry {
                key: "e-7".into(),
                entity: 77,
                name: "OfflineEntity".into(),
                components: vec![SnapshotComponentEntry {
                    name: "my_crate::Counter".into(),
                    value_json: "{\"count\":4}".into(),
                }],
                summary: EntitySummaryRow {
                    entity: 77,
                    name: "OfflineEntity".into(),
                    component_count: 1,
                    components: vec!["Counter".into()],
                    parent: None,
                    child_count: 0,
                },
            }],
            resources: vec![SnapshotResourceEntry {
                name: "my_crate::Settings".into(),
                value_json: "{\"mode\":\"fast\"}".into(),
            }],
            byte_size: 128,
        },
        trace: TracePage::default(),
    });
    super::socket_bridge::save_post_mortem_for_test(&path, &archive).unwrap();

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorLoadSnapshotFileRequest {
            path: path.to_string_lossy().into_owned(),
        },
    });
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .get::<InspectorSession>(page)
                .is_some_and(|session| session.active_runtime == "offline-1:cli-42")
        })
        .expect("offline snapshot should load");
    app.update();

    let session = app.world().get::<InspectorSession>(page).unwrap();
    assert_eq!(session.active_runtime, "offline-1:cli-42");
    assert!(session.selected_entity.is_none());
    assert!(session.selected_resource.is_none());
    assert!(session.entity_detail.is_none());
    assert!(session.resource_detail.is_none());
    assert!(session.diff.is_none());
    assert!(session.compare_before.is_none());
    assert!(session.compare_after.is_none());
    assert_eq!(session.world.resources.len(), 1);
    let projected = app
        .world()
        .get::<UiState<InspectorUiState>>(page)
        .and_then(|state| state.retained.as_ref())
        .expect("projected ui state");
    assert!(!projected.mutation_unlocked);

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorSelectEntityRequest { entity: Some(77) },
    });
    app.update();
    let entity_detail = app
        .world()
        .get::<InspectorSession>(page)
        .unwrap()
        .entity_detail
        .clone()
        .expect("offline entity detail should populate");
    assert_eq!(entity_detail.name, "OfflineEntity");
    assert_eq!(entity_detail.components[0].short_name, "Counter");

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorSelectResourceRequest {
            resource_name: Some("my_crate::Settings".into()),
        },
    });
    app.update();
    let resource_detail = app
        .world()
        .get::<InspectorSession>(page)
        .unwrap()
        .resource_detail
        .clone()
        .expect("offline resource detail should populate");
    assert_eq!(resource_detail.short_name, "Settings");

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorMutateComponentRequest {
            entity: page.to_bits(),
            component_name: "Name".into(),
            field_path: String::new(),
            new_value_json: "\"hijack\"".into(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorRollbackMutationRequest {
            mutation_id: "mut-1".into(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorTraceToggleRequest { recording: true },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorSnapshotCaptureRequest {
            label: "should-not-capture".into(),
        },
    });
    app.update();

    assert!(
        !app.world_mut()
            .query::<&TraceSession>()
            .iter(app.world())
            .any(|session| session.recording)
    );
    let local_snapshots = app
        .world_mut()
        .query::<&SnapshotRecord>()
        .iter(app.world())
        .count();
    assert_eq!(local_snapshots, 0);
    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .status_error
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn external_socket_runtime_queries_run_off_thread_and_block_mutations() {
    let dir = TestTempDir::new("vmux-inspector-socket").unwrap();
    let sock_path = dir.join(format!("cli-{}.sock", std::process::id()));
    let listener = crate::platform::bind_private_for_test(&sock_path).unwrap();
    listener.set_nonblocking(false).unwrap();
    let pid = std::process::id();
    let server_thread = std::thread::spawn(move || {
        for _ in 0..5 {
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let req: InspectRemoteRequest = serde_json::from_str(line.trim()).unwrap();
            let resp = match req {
                InspectRemoteRequest::Runtimes => {
                    InspectRemoteResponse::Runtimes(vec![RuntimeTargetRow {
                        id: "cli-live".into(),
                        kind: RuntimeKind::Cli,
                        label: "CLI".into(),
                        target_profile: "cli".into(),
                        sdk_revision: "0.0.35".into(),
                        pid,
                        status: ConnectionStatus::Connected,
                        read_only: true,
                    }])
                }
                InspectRemoteRequest::Graph => InspectRemoteResponse::Graph(PluginGraphSnapshot {
                    runtime_id: "cli-live".into(),
                    ..Default::default()
                }),
                InspectRemoteRequest::World(_) => InspectRemoteResponse::World(WorldPage {
                    summary: WorldSummary {
                        entity_count: 12,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                InspectRemoteRequest::Trace(_) => InspectRemoteResponse::Trace(TracePage {
                    total_recorded: 5,
                    ..Default::default()
                }),
                InspectRemoteRequest::Entity(bits) => {
                    InspectRemoteResponse::Entity(Some(EntityDetail {
                        entity: bits,
                        name: "RemoteCliEntity".into(),
                        ..Default::default()
                    }))
                }
                _ => InspectRemoteResponse::Runtimes(Vec::new()),
            };
            let out = format!("{}\n", serde_json::to_string(&resp).unwrap());
            let mut writer = stream;
            let _ = writer.write_all(out.as_bytes());
        }
    });

    let mut app = build_inspector_app();
    app.world_mut()
        .query::<&mut super::socket_bridge::SocketDiscoveryConfig>()
        .single_mut(app.world_mut())
        .unwrap()
        .sockets_dir = Some(dir.path().to_path_buf());
    let page = app.world_mut().spawn(InspectorSession::default()).id();
    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.iter_entities().any(|entity| {
                entity.contains::<super::socket_bridge::OnlineSocket>()
                    && entity
                        .get::<super::socket_bridge::RuntimeTarget>()
                        .is_some_and(|target| target.0.id == "cli-live")
            })
        })
        .expect("async socket discovery job did not complete");

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorSelectRuntimeRequest {
            runtime_id: "cli-live".into(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorSelectEntityRequest { entity: Some(88) },
    });

    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<InspectorSession>(page).is_some_and(|session| {
                session.world.summary.entity_count == 12 && session.entity_detail.is_some()
            })
        })
        .expect("async socket query job did not complete");

    let session = app.world().get::<InspectorSession>(page).unwrap();
    assert_eq!(session.graph.runtime_id, "cli-live");
    assert_eq!(session.trace.total_recorded, 5);
    assert_eq!(
        session.entity_detail.as_ref().unwrap().name,
        "RemoteCliEntity"
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorMutateComponentRequest {
            entity: 88,
            component_name: "Name".into(),
            field_path: String::new(),
            new_value_json: "\"nope\"".into(),
            actor: vmux_api::inspect::MutationActor::Human,
        },
    });
    app.update();
    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .status_error
            .as_deref()
            .is_some_and(|err| err.contains("local dev runtime"))
    );
    let _ = server_thread.join();
}

#[derive(Resource, Default)]
struct SeenCaptureIds(Vec<u64>);

fn record_capture_ids(
    mut requests: MessageReader<vmux_inspect::InspectSnapshotCaptureRequest>,
    mut seen: ResMut<SeenCaptureIds>,
) {
    for req in requests.read() {
        seen.0.push(req.correlation_id);
    }
}

#[test]
fn diff_jobs_despawn_and_respect_runtime_generation_and_correlation_ids_are_distinct() {
    let mut app = App::new();
    app.init_resource::<SeenCaptureIds>()
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TestCorePlugins,
            JobsPlugin,
            vmux_feature::RegistryPlugin,
            InspectProbePlugin,
            super::service_bridge::ServiceInspectPlugin,
            super::socket_bridge::SocketInspectPlugin,
            super::snapshot::SnapshotPlugin,
            super::tool::InspectToolPlugin,
        ))
        .add_systems(
            Update,
            record_capture_ids.before(vmux_inspect::InspectProbeUpdateSet),
        );
    let page = app.world_mut().spawn(InspectorSession::default()).id();
    app.update();

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorSnapshotCaptureRequest {
            label: "ui-capture".into(),
        },
    });
    app.world_mut().write_message(ToolQueryRequest {
        request_id: AgentRequestId([7; 16]),
        query: AgentRequest::try_from(AgentPayload(&super::tool::dispatch::AgentInspectSnapshot {
            capture: true,
            label: Some("agent-capture".into()),
        }))
        .unwrap(),
    });
    TestDriver(&mut app).update_n(2);

    let capture_ids = &app.world().resource::<SeenCaptureIds>().0;
    assert_eq!(capture_ids.len(), 2);
    assert_ne!(capture_ids[0], capture_ids[1]);

    let before = std::sync::Arc::new(SnapshotData {
        id: "snap-before".into(),
        ..Default::default()
    });
    let after = std::sync::Arc::new(SnapshotData {
        id: "snap-after".into(),
        ..Default::default()
    });

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorSnapshotDiffRequest {
            before_id: "snap-before".into(),
            after_id: Some("snap-after".into()),
            live: false,
        },
    });
    app.world_mut().flush();
    let diff_corr = TestDriver(&mut app)
        .drain_messages::<vmux_inspect::InspectDiffPrepareRequest>()
        .pop()
        .unwrap()
        .correlation_id;
    app.world_mut()
        .write_message(vmux_inspect::InspectDiffPrepared {
            correlation_id: diff_corr,
            result: Ok((before, after)),
        });
    app.update();

    app.world_mut()
        .get_mut::<InspectorSession>(page)
        .unwrap()
        .runtime_generation += 1;

    TestDriver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .iter_entities()
                .all(|entity| !entity.contains::<vmux_ecs::Operation>())
        })
        .expect("diff job leaked");

    assert!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .diff
            .is_none()
    );
}

#[test]
fn offline_snapshot_projects_when_remote_refresh_needed_even_if_dirty_was_cleared() {
    let mut app = build_inspector_app();
    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: InspectorPlugin::url().into(),
                ..Default::default()
            },
            InspectorSession::default(),
        ))
        .id();
    let offline_id = "offline-1:demo".to_string();
    let snap = PostMortemSnapshot {
        runtime: RuntimeTargetRow {
            id: offline_id.clone(),
            kind: RuntimeKind::Cli,
            label: "Demo".into(),
            target_profile: "cli".into(),
            sdk_revision: "0.0.35".into(),
            pid: 42,
            status: ConnectionStatus::OfflineSnapshot,
            read_only: true,
        },
        graph: PluginGraphSnapshot::default(),
        snapshot: SnapshotData {
            id: "snap-demo".into(),
            trace_sequence: 1,
            entities: vec![SnapshotEntityEntry {
                key: "e-42".into(),
                entity: 42,
                name: "TargetEntity".into(),
                components: vec![],
                summary: EntitySummaryRow {
                    entity: 42,
                    name: "TargetEntity".into(),
                    component_count: 1,
                    components: vec!["Counter".into()],
                    parent: None,
                    child_count: 0,
                },
            }],
            resources: vec![],
            byte_size: 64,
        },
        trace: TracePage::default(),
    };
    app.world_mut().spawn((
        super::socket_bridge::RuntimeTarget(snap.runtime.clone()),
        super::socket_bridge::OfflinePostMortem(snap),
    ));
    {
        let mut session = app.world_mut().get_mut::<InspectorSession>(page).unwrap();
        session.active_runtime = offline_id;
        session.selected_entity = Some(42);
        session.remote_refresh_needed = true;
        session.dirty = false;
    }

    app.update();

    let session = app.world().get::<InspectorSession>(page).unwrap();
    assert!(!session.remote_refresh_needed);
    assert_eq!(
        session
            .entity_detail
            .as_ref()
            .map(|detail| detail.name.as_str()),
        Some("TargetEntity")
    );
}

#[test]
fn stale_diff_generation_does_not_overwrite_newer_diff_and_prepare_error_clears_pending() {
    let mut app = build_inspector_app();
    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: InspectorPlugin::url().into(),
                ..Default::default()
            },
            InspectorSession::default(),
        ))
        .id();
    app.update();

    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorSnapshotDiffRequest {
            before_id: "snap-1".into(),
            after_id: Some("snap-2".into()),
            live: false,
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: InspectorSnapshotDiffRequest {
            before_id: "snap-2".into(),
            after_id: Some("snap-3".into()),
            live: false,
        },
    });
    app.world_mut().flush();
    let corrs: Vec<u64> = TestDriver(&mut app)
        .drain_messages::<vmux_inspect::InspectDiffPrepareRequest>()
        .into_iter()
        .map(|req| req.correlation_id)
        .collect();
    assert_eq!(corrs.len(), 2);

    let before = std::sync::Arc::new(SnapshotData {
        id: "snap-1".into(),
        ..Default::default()
    });
    let after = std::sync::Arc::new(SnapshotData {
        id: "snap-2".into(),
        ..Default::default()
    });
    app.world_mut()
        .get_mut::<InspectorSession>(page)
        .unwrap()
        .diff_pending = true;
    app.world_mut()
        .write_message(vmux_inspect::InspectDiffPrepared {
            correlation_id: corrs[0],
            result: Ok((before, after)),
        });
    app.world_mut()
        .write_message(vmux_inspect::InspectDiffPrepared {
            correlation_id: corrs[1],
            result: Err("snapshot missing".into()),
        });
    app.update();

    let session = app.world().get::<InspectorSession>(page).unwrap();
    assert!(!session.diff_pending);
    assert!(session.diff.is_none());
    assert_eq!(session.status_error.as_deref(), Some("snapshot missing"));
}

#[test]
fn trace_and_entity_load_more_deduplicate_and_reset_on_filter_change() {
    let mut app = build_inspector_app();
    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "vmux://debug/timeline".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            InspectorSession::default(),
        ))
        .id();
    app.update();

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorTraceLoadMoreRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorTraceLoadMoreRequest,
    });
    app.world_mut().flush();
    {
        let session = app.world().get::<InspectorSession>(page).unwrap();
        assert_eq!(session.trace_limit, 300);
        assert!(session.trace_loading_more);
    }
    app.update();
    assert!(
        !app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .trace_loading_more
    );

    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorTraceFilterRequest {
            boundary: None,
            search: "foo".into(),
            entity: None,
            from_seq: None,
            to_seq: None,
        },
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<InspectorSession>(page)
            .unwrap()
            .trace_limit,
        200
    );

    app.world_mut()
        .get_mut::<InspectorSession>(page)
        .unwrap()
        .world
        .total_matching = 500;
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorEntitiesLoadMoreRequest,
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorEntitiesLoadMoreRequest,
    });
    app.world_mut().flush();
    {
        let session = app.world().get::<InspectorSession>(page).unwrap();
        assert_eq!(session.entity_limit, 200);
        assert!(session.entities_loading_more);
    }
    app.world_mut().trigger(UiEvent {
        page,
        payload: crate::InspectorFilterRequest {
            search: "bar".into(),
            component_filter: String::new(),
            plugin_owner: String::new(),
            offset: 0,
        },
    });
    app.world_mut().flush();
    let session = app.world().get::<InspectorSession>(page).unwrap();
    assert_eq!(session.entity_limit, 100);
    assert!(!session.entities_loading_more);
}
