#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::process;
use std::sync::Arc;
#[cfg(unix)]
use std::thread;
use std::time::Duration;

use bevy_app::prelude::*;
#[cfg(feature = "tool")]
use bevy_ecs::prelude::*;
#[cfg(feature = "tool")]
use vmux_api::BinEvent;
use vmux_api::inspect::{
    AgentPromptKind, ConnectionStatus, EntitySummaryRow, InspectorView, MutationActor,
    PluginGraphSnapshot, PostMortemSnapshot, RuntimeKind, RuntimeTargetRow, SnapshotComponentEntry,
    SnapshotData, SnapshotDiff, SnapshotEntityEntry, SnapshotResourceEntry, TracePage,
};
#[cfg(unix)]
use vmux_api::inspect::{
    EntityDetail, InspectRemoteRequest, InspectRemoteResponse, WorldPage, WorldSummary,
};
#[cfg(feature = "tool")]
use vmux_api::protocol::{AgentPayload, AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::{PageMetadata, PageOpenRequest};
use vmux_inspect::{InspectProbePlugin, PostMortemArchive, SnapshotRecord, TraceSession, Watchers};
use vmux_job::JobsPlugin;
use vmux_test::{Driver, TempDir, TestCorePlugins};
#[cfg(feature = "tool")]
use vmux_tool::QueryRequest;
#[cfg(feature = "tool")]
use vmux_transport::ServiceRequest;

use crate::{
    EntitiesLoadMoreRequest, FilterRequest, InspectorPlugin, LoadSnapshotFileRequest,
    MutateComponentRequest, MutationUnlockRequest, OpenSourceRequest, PromptDispatchRequest,
    PromptRequest, RollbackMutationRequest, RouteView, SelectEntityRequest, SelectResourceRequest,
    SelectRuntimeRequest, Session, Snapshot, SnapshotCaptureRequest, SnapshotDiffRequest,
    TraceFilterRequest, TraceLoadMoreRequest, TraceToggleRequest,
};

#[cfg(feature = "tool")]
use super::tool::dispatch::AgentInspectSnapshot;

fn build_inspector_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        TestCorePlugins,
        vmux_manifest::RegistryPlugin,
        JobsPlugin,
        InspectProbePlugin,
        InspectorPlugin,
    ));
    app.finish();
    app.cleanup();
    app
}

#[test]
fn route_view_parses_paths_and_urls() {
    assert_eq!(RouteView::from("app://inspect/").0, InspectorView::Plugins);
    assert_eq!(
        RouteView::from("app://inspect/plugins").0,
        InspectorView::Plugins
    );
    assert_eq!(RouteView::from("app://inspect/ecs").0, InspectorView::Ecs);
    assert_eq!(
        RouteView::from("app://inspect/snapshots").0,
        InspectorView::Snapshots
    );
    assert_eq!(
        RouteView::from("app://inspect/timeline").0,
        InspectorView::Timeline
    );
    assert_eq!(RouteView::from("/ecs?component=Name").0, InspectorView::Ecs);
}

#[test]
fn watcher_refcount_tracks_page_lifetime_and_projects_state() {
    let mut app = build_inspector_app();
    assert!(
        !(app
            .world_mut()
            .query::<&Watchers>()
            .single(app.world())
            .unwrap()
            .count
            > 0)
    );

    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "app://inspect/ecs".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            Session::default(),
        ))
        .id();
    app.update();

    assert!(
        app.world_mut()
            .query::<&Watchers>()
            .single(app.world())
            .unwrap()
            .count
            > 0
    );
    let state = app
        .world()
        .get::<Snapshot>(page)
        .cloned()
        .expect("inspector snapshot should project when session is open");
    assert_eq!(state.view, InspectorView::Ecs);
    assert!(!state.runtimes.is_empty());

    app.world_mut().despawn(page);
    app.update();
    assert!(
        !(app
            .world_mut()
            .query::<&Watchers>()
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
                url: "app://inspect/plugins".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            Session::default(),
        ))
        .id();
    app.update();

    app.world_mut().write_message(OpenSourceRequest {
        target: page,
        file: "crates/sdk/vmux_inspect/src/lib.rs".to_string(),
        line: Some(12),
    });
    app.world_mut().write_message(PromptRequest {
        target: page,
        kind: AgentPromptKind::Explain,
        target_label: "Layout".to_string(),
    });
    app.update();

    let opens = Driver(&mut app).drain_messages::<PageOpenRequest>();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].url.starts_with("file://"));
    assert!(opens[0].url.ends_with("#L12"));

    let prompts = Driver(&mut app).drain_messages::<PromptDispatchRequest>();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].target, page);
    assert_eq!(prompts[0].kind, AgentPromptKind::Explain);
    assert!(prompts[0].prompt.contains("Layout"));
}

#[cfg(feature = "tool")]
#[test]
fn snapshot_capture_and_tool_queries_work_through_shared_contracts() {
    let mut app = build_inspector_app();
    let page = app.world_mut().spawn(Session::default()).id();
    app.update();

    app.world_mut().write_message(SnapshotCaptureRequest {
        target: page,
        label: "baseline".to_string(),
    });
    app.update();

    let snap_id = app
        .world()
        .get::<Session>(page)
        .unwrap()
        .snapshots
        .first()
        .expect("captured snapshot should appear")
        .id
        .clone();

    app.world_mut().write_message(SnapshotDiffRequest {
        target: page,
        before_id: snap_id.clone(),
        after_id: None,
        live: true,
    });
    app.update();

    #[vmux_api::agent]
    struct AgentInspectGraph;

    let request_id = AgentRequestId::default();
    app.world_mut().write_message(QueryRequest {
        request_id,
        query: AgentRequest::try_from(AgentPayload(&AgentInspectGraph)).expect("encode"),
    });
    app.update();

    let responses = Driver(&mut app).drain_messages::<ServiceRequest>();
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
    let page = app.world_mut().spawn(Session::default()).id();
    app.update();

    app.world_mut().write_message(PromptRequest {
        target: page,
        kind: AgentPromptKind::ModifyPlugin,
        target_label: "InspectorPlugin".to_string(),
    });
    app.update();
    let prompts = Driver(&mut app).drain_messages::<PromptDispatchRequest>();
    assert_eq!(prompts.len(), 1);
    let prompt = prompts[0].prompt.as_str();
    assert!(prompt.contains("VMX-222"));
    assert!(prompt.contains("worktree"));
    assert!(prompt.contains("approval"));
    assert!(prompt.contains("rollback"));

    app.world_mut().write_message(MutationUnlockRequest {
        target: page,
        unlocked: true,
    });
    app.update();
    assert!(app.world().get::<Session>(page).unwrap().mutation_unlocked);

    app.world_mut().write_message(MutateComponentRequest {
        target: page,
        entity: page.to_bits(),
        component_name: "NonExistent".to_string(),
        field_path: String::new(),
        new_value_json: "{}".to_string(),
        actor: MutationActor::Human,
    });
    app.world_mut().write_message(RollbackMutationRequest {
        target: page,
        mutation_id: "mut-missing".to_string(),
        actor: MutationActor::Human,
    });
    app.update();
    assert!(
        app.world()
            .get::<Session>(page)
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
                url: "app://inspect/ecs".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            Session::default(),
        ))
        .id();
    app.update();

    app.world_mut().write_message(MutationUnlockRequest {
        target: page,
        unlocked: true,
    });
    app.update();
    {
        let mut session = app.world_mut().get_mut::<Session>(page).unwrap();
        session.selected_entity = Some(999);
        session.selected_resource = Some("StaleRes".into());
        session.compare_before = Some("snap-a".into());
        session.compare_after = Some("snap-b".into());
        session.diff = Some(SnapshotDiff::default());
    }

    let dir = TempDir::new("vmux-inspector-offline").unwrap();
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

    app.world_mut().write_message(LoadSnapshotFileRequest {
        target: page,
        path: path.to_string_lossy().into_owned(),
    });
    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .get::<Session>(page)
                .is_some_and(|session| session.active_runtime == "offline-1:cli-42")
        })
        .expect("offline snapshot should load");
    app.update();

    let session = app.world().get::<Session>(page).unwrap();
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
        .get::<Snapshot>(page)
        .expect("projected snapshot");
    assert!(!projected.mutation_unlocked);

    app.world_mut().write_message(SelectEntityRequest {
        target: page,
        entity: Some(77),
    });
    app.update();
    let entity_detail = app
        .world()
        .get::<Session>(page)
        .unwrap()
        .entity_detail
        .clone()
        .expect("offline entity detail should populate");
    assert_eq!(entity_detail.name, "OfflineEntity");
    assert_eq!(entity_detail.components[0].short_name, "Counter");

    app.world_mut().write_message(SelectResourceRequest {
        target: page,
        resource_name: Some("my_crate::Settings".into()),
    });
    app.update();
    let resource_detail = app
        .world()
        .get::<Session>(page)
        .unwrap()
        .resource_detail
        .clone()
        .expect("offline resource detail should populate");
    assert_eq!(resource_detail.short_name, "Settings");

    app.world_mut().write_message(MutateComponentRequest {
        target: page,
        entity: page.to_bits(),
        component_name: "Name".into(),
        field_path: String::new(),
        new_value_json: "\"hijack\"".into(),
        actor: MutationActor::Human,
    });
    app.world_mut().write_message(RollbackMutationRequest {
        target: page,
        mutation_id: "mut-1".into(),
        actor: MutationActor::Human,
    });
    app.world_mut().write_message(TraceToggleRequest {
        target: page,
        recording: true,
    });
    app.world_mut().write_message(SnapshotCaptureRequest {
        target: page,
        label: "should-not-capture".into(),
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
            .get::<Session>(page)
            .unwrap()
            .status_error
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn external_socket_runtime_queries_run_off_thread_and_block_mutations() {
    let dir = TempDir::new("vmux-inspector-socket").unwrap();
    let sock_path = dir.join(format!("cli-{}.sock", process::id()));
    let listener = crate::platform::bind_private_for_test(&sock_path).unwrap();
    listener.set_nonblocking(false).unwrap();
    let pid = process::id();
    let server_thread = thread::spawn(move || {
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
    let page = app.world_mut().spawn(Session::default()).id();
    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.iter_entities().any(|entity| {
                entity.contains::<super::socket_bridge::OnlineSocket>()
                    && entity
                        .get::<super::socket_bridge::RuntimeTarget>()
                        .is_some_and(|target| target.0.id == "cli-live")
            })
        })
        .expect("async socket discovery job did not complete");

    app.world_mut().write_message(SelectRuntimeRequest {
        target: page,
        runtime_id: "cli-live".into(),
    });
    app.world_mut().write_message(SelectEntityRequest {
        target: page,
        entity: Some(88),
    });

    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<Session>(page).is_some_and(|session| {
                session.world.summary.entity_count == 12 && session.entity_detail.is_some()
            })
        })
        .expect("async socket query job did not complete");

    let session = app.world().get::<Session>(page).unwrap();
    assert_eq!(session.graph.runtime_id, "cli-live");
    assert_eq!(session.trace.total_recorded, 5);
    assert_eq!(
        session.entity_detail.as_ref().unwrap().name,
        "RemoteCliEntity"
    );

    app.world_mut().write_message(MutateComponentRequest {
        target: page,
        entity: 88,
        component_name: "Name".into(),
        field_path: String::new(),
        new_value_json: "\"nope\"".into(),
        actor: MutationActor::Human,
    });
    app.update();
    assert!(
        app.world()
            .get::<Session>(page)
            .unwrap()
            .status_error
            .as_deref()
            .is_some_and(|err| err.contains("local dev runtime"))
    );
    let _ = server_thread.join();
}

#[cfg(feature = "tool")]
#[derive(Resource, Default)]
struct SeenCaptureIds(Vec<u64>);

#[cfg(feature = "tool")]
fn record_capture_ids(
    mut requests: MessageReader<vmux_inspect::SnapshotCaptureRequest>,
    mut seen: ResMut<SeenCaptureIds>,
) {
    for req in requests.read() {
        seen.0.push(req.correlation_id);
    }
}

#[cfg(feature = "tool")]
#[test]
fn diff_jobs_despawn_and_respect_runtime_generation_and_correlation_ids_are_distinct() {
    let mut app = App::new();
    app.init_resource::<SeenCaptureIds>()
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TestCorePlugins,
            JobsPlugin,
            vmux_manifest::RegistryPlugin,
            InspectProbePlugin,
            InspectorPlugin,
        ))
        .add_systems(
            Update,
            record_capture_ids.before(vmux_inspect::InspectProbeUpdateSet),
        );
    let page = app.world_mut().spawn(Session::default()).id();
    app.update();

    app.world_mut().write_message(SnapshotCaptureRequest {
        target: page,
        label: "ui-capture".into(),
    });
    app.world_mut().write_message(QueryRequest {
        request_id: AgentRequestId([7; 16]),
        query: AgentRequest::try_from(AgentPayload(&AgentInspectSnapshot {
            capture: true,
            label: Some("agent-capture".into()),
        }))
        .unwrap(),
    });
    Driver(&mut app).update_n(2);

    let capture_ids = &app.world().resource::<SeenCaptureIds>().0;
    assert_eq!(capture_ids.len(), 2);
    assert_ne!(capture_ids[0], capture_ids[1]);

    let mut diff_app = App::new();
    diff_app
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TestCorePlugins,
            JobsPlugin,
            InspectorPlugin,
        ))
        .add_message::<vmux_inspect::SnapshotCaptureRequest>()
        .add_message::<vmux_inspect::SnapshotCaptured>()
        .add_message::<vmux_inspect::SnapshotDeleteRequest>()
        .add_message::<vmux_inspect::SnapshotDeleted>()
        .add_message::<vmux_inspect::SnapshotPinRequest>()
        .add_message::<vmux_inspect::SnapshotPinned>()
        .add_message::<vmux_inspect::DiffPrepareRequest>()
        .add_message::<vmux_inspect::DiffPrepared>()
        .add_message::<vmux_inspect::TraceControlRequest>()
        .add_message::<vmux_inspect::TraceRecordRequest>()
        .add_message::<vmux_inspect::MutationUnlockRequest>()
        .add_message::<vmux_inspect::MutationUnlockResponse>()
        .add_message::<vmux_inspect::MutateComponentRequest>()
        .add_message::<vmux_inspect::MutateComponentReply>()
        .add_message::<vmux_inspect::RollbackMutationRequest>()
        .add_message::<vmux_inspect::RollbackMutationReply>()
        .add_message::<vmux_inspect::RuntimesRequest>()
        .add_message::<vmux_inspect::RuntimesResponse>()
        .add_message::<vmux_inspect::GraphRequest>()
        .add_message::<vmux_inspect::GraphResponse>()
        .add_message::<vmux_inspect::WorldRequest>()
        .add_message::<vmux_inspect::WorldResponse>()
        .add_message::<vmux_inspect::EntityRequest>()
        .add_message::<vmux_inspect::EntityResponse>()
        .add_message::<vmux_inspect::ResourceRequest>()
        .add_message::<vmux_inspect::ResourceResponse>()
        .add_message::<vmux_inspect::SnapshotsListRequest>()
        .add_message::<vmux_inspect::SnapshotsListed>()
        .add_message::<vmux_inspect::TraceQueryRequest>()
        .add_message::<vmux_inspect::TraceQueryResponse>();
    let diff_page = diff_app.world_mut().spawn(Session::default()).id();
    diff_app.update();

    let before = Arc::new(SnapshotData {
        id: "snap-before".into(),
        ..Default::default()
    });
    let after = Arc::new(SnapshotData {
        id: "snap-after".into(),
        ..Default::default()
    });

    diff_app.world_mut().write_message(SnapshotDiffRequest {
        target: diff_page,
        before_id: "snap-before".into(),
        after_id: Some("snap-after".into()),
        live: false,
    });
    diff_app.update();
    let diff_corr = Driver(&mut diff_app)
        .drain_messages::<vmux_inspect::DiffPrepareRequest>()
        .pop()
        .unwrap()
        .correlation_id;
    diff_app
        .world_mut()
        .write_message(vmux_inspect::DiffPrepared {
            correlation_id: diff_corr,
            result: Ok((before, after)),
        });
    diff_app.update();

    diff_app
        .world_mut()
        .get_mut::<Session>(diff_page)
        .unwrap()
        .runtime_generation += 1;

    Driver(&mut diff_app)
        .drive_until(Duration::from_secs(5), |world| {
            world
                .iter_entities()
                .all(|entity| !entity.contains::<vmux_ecs::Operation>())
        })
        .expect("diff job leaked");

    assert!(
        diff_app
            .world()
            .get::<Session>(diff_page)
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
                url: "app://inspect/".into(),
                ..Default::default()
            },
            Session::default(),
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
        let mut session = app.world_mut().get_mut::<Session>(page).unwrap();
        session.active_runtime = offline_id;
        session.selected_entity = Some(42);
        session.remote_refresh_needed = true;
        session.dirty = false;
    }

    app.update();

    let session = app.world().get::<Session>(page).unwrap();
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
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        TestCorePlugins,
        JobsPlugin,
        InspectorPlugin,
    ))
    .add_message::<vmux_inspect::SnapshotCaptureRequest>()
    .add_message::<vmux_inspect::SnapshotCaptured>()
    .add_message::<vmux_inspect::SnapshotDeleteRequest>()
    .add_message::<vmux_inspect::SnapshotDeleted>()
    .add_message::<vmux_inspect::SnapshotPinRequest>()
    .add_message::<vmux_inspect::SnapshotPinned>()
    .add_message::<vmux_inspect::DiffPrepareRequest>()
    .add_message::<vmux_inspect::DiffPrepared>()
    .add_message::<vmux_inspect::TraceControlRequest>()
    .add_message::<vmux_inspect::TraceRecordRequest>()
    .add_message::<vmux_inspect::MutationUnlockRequest>()
    .add_message::<vmux_inspect::MutationUnlockResponse>()
    .add_message::<vmux_inspect::MutateComponentRequest>()
    .add_message::<vmux_inspect::MutateComponentReply>()
    .add_message::<vmux_inspect::RollbackMutationRequest>()
    .add_message::<vmux_inspect::RollbackMutationReply>();
    #[cfg(feature = "tool")]
    app.add_message::<vmux_inspect::RuntimesRequest>()
        .add_message::<vmux_inspect::RuntimesResponse>()
        .add_message::<vmux_inspect::GraphRequest>()
        .add_message::<vmux_inspect::GraphResponse>()
        .add_message::<vmux_inspect::WorldRequest>()
        .add_message::<vmux_inspect::WorldResponse>()
        .add_message::<vmux_inspect::EntityRequest>()
        .add_message::<vmux_inspect::EntityResponse>()
        .add_message::<vmux_inspect::ResourceRequest>()
        .add_message::<vmux_inspect::ResourceResponse>()
        .add_message::<vmux_inspect::SnapshotsListRequest>()
        .add_message::<vmux_inspect::SnapshotsListed>()
        .add_message::<vmux_inspect::TraceQueryRequest>()
        .add_message::<vmux_inspect::TraceQueryResponse>();
    let page = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: "app://inspect/".into(),
                ..Default::default()
            },
            Session::default(),
        ))
        .id();
    app.update();

    app.world_mut().write_message(SnapshotDiffRequest {
        target: page,
        before_id: "snap-1".into(),
        after_id: Some("snap-2".into()),
        live: false,
    });
    app.world_mut().write_message(SnapshotDiffRequest {
        target: page,
        before_id: "snap-2".into(),
        after_id: Some("snap-3".into()),
        live: false,
    });
    app.update();
    let corrs: Vec<u64> = Driver(&mut app)
        .drain_messages::<vmux_inspect::DiffPrepareRequest>()
        .into_iter()
        .map(|req| req.correlation_id)
        .collect();
    assert_eq!(corrs.len(), 2);

    let before = Arc::new(SnapshotData {
        id: "snap-1".into(),
        ..Default::default()
    });
    let after = Arc::new(SnapshotData {
        id: "snap-2".into(),
        ..Default::default()
    });
    app.world_mut()
        .get_mut::<Session>(page)
        .unwrap()
        .diff_pending = true;
    app.world_mut().write_message(vmux_inspect::DiffPrepared {
        correlation_id: corrs[0],
        result: Ok((before, after)),
    });
    app.world_mut().write_message(vmux_inspect::DiffPrepared {
        correlation_id: corrs[1],
        result: Err("snapshot missing".into()),
    });
    app.update();

    let session = app.world().get::<Session>(page).unwrap();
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
                url: "app://inspect/timeline".to_string(),
                title: "Debug".to_string(),
                ..Default::default()
            },
            Session::default(),
        ))
        .id();
    app.update();

    app.world_mut()
        .write_message(TraceLoadMoreRequest { target: page });
    app.world_mut()
        .write_message(TraceLoadMoreRequest { target: page });
    app.update();
    {
        let session = app.world().get::<Session>(page).unwrap();
        assert_eq!(session.trace_limit, 300);
        assert!(!session.trace_loading_more);
    }

    app.world_mut().write_message(TraceFilterRequest {
        target: page,
        boundary: None,
        search: "foo".into(),
        entity: None,
        from_seq: None,
        to_seq: None,
    });
    app.update();
    assert_eq!(app.world().get::<Session>(page).unwrap().trace_limit, 200);

    app.world_mut()
        .get_mut::<Session>(page)
        .unwrap()
        .world
        .total_matching = 500;
    app.world_mut()
        .write_message(EntitiesLoadMoreRequest { target: page });
    app.world_mut()
        .write_message(EntitiesLoadMoreRequest { target: page });
    app.update();
    {
        let session = app.world().get::<Session>(page).unwrap();
        assert_eq!(session.entity_limit, 200);
        assert!(!session.entities_loading_more);
    }
    app.world_mut().write_message(FilterRequest {
        target: page,
        search: "bar".into(),
        component_filter: String::new(),
        plugin_owner: String::new(),
        offset: 0,
    });
    app.update();
    let session = app.world().get::<Session>(page).unwrap();
    assert_eq!(session.entity_limit, 100);
    assert!(!session.entities_loading_more);
}
