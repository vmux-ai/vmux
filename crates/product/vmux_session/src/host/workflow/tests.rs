use super::*;
use bevy_ecs::system::RunSystemOnce;

use vmux_manifest::manifest::{PaneContext, PaneContextMatch};

#[test]
fn pane_contexts_and_tool_pane_actions_filter_and_dispatch_by_active_url() {
    assert!(PaneContextMatch::from((PaneContext::Web, "https://github.com/vmux-ai/vmux")).0);
    assert!(!PaneContextMatch::from((PaneContext::Web, "vmux://terminal/1")).0);
    assert!(PaneContextMatch::from((PaneContext::Editor, "file:///tmp/main.rs")).0);
    assert!(PaneContextMatch::from((PaneContext::Terminal, "vmux://terminal/1")).0);
    assert!(PaneContextMatch::from((PaneContext::Knowledge, "vmux://knowledge/notes/a.md")).0);
    assert!(PaneContextMatch::from((PaneContext::Containers, "vmux://vm/docker/containers")).0);

    let mut app = App::new();
    app.add_plugins((crate::QueuePlugin, WorkflowRunPlugin));
    let manifest = FeatureManifest::try_from(
        r#"(
            tools: [
                (
                    name: "read_terminal",
                    description: "Read terminal output",
                    input_schema: (type: Object),
                    pane_action: Some((
                        title: "Diagnose terminal",
                        contexts: [Terminal],
                        execution: ForegroundSession,
                        prompt: "Diagnose the active terminal.",
                    )),
                ),
            ],
        )"#,
    )
    .unwrap();
    assert!(
        PaneContextMatch::from((
            manifest.tools[0].pane_action.as_ref().unwrap(),
            "vmux://terminal/1",
        ))
        .0
    );
    assert!(
        !PaneContextMatch::from((
            manifest.tools[0].pane_action.as_ref().unwrap(),
            "https://example.com",
        ))
        .0
    );
    app.world_mut().spawn(manifest);
    app.update();

    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: RunWorkflowRequest {
            workflow_id: "tool:read_terminal".into(),
            target_url: Some("vmux://terminal/1".into()),
            selected_tools: vec!["read_terminal".into()],
            extra_prompt: None,
        },
    });
    app.update();

    let active = app
        .world_mut()
        .query::<&ActiveWorkflowRun>()
        .single(app.world())
        .unwrap()
        .0
        .clone()
        .expect("tool pane action must start an active workflow run");
    assert_eq!(active.workflow_id, "tool:read_terminal");
    assert_eq!(active.title, "Diagnose terminal");
}

#[test]
fn workflow_run_spawns_background_start_request_and_tracks_open_and_cancel() {
    let mut app = App::new();
    app.add_plugins((crate::QueuePlugin, WorkflowRunPlugin));
    let manifest = FeatureManifest::try_from(
        r#"(
            workflows: [
                (
                    id: "knowledge_note_from_page",
                    slash: "note",
                    title: "Take note from page",
                    description: "Save note",
                    icon: "Brain",
                    surfaces: [BrowserToolbar, SlashCommand, CommandBar],
                    default_tools: ["browser_read_page", "write_knowledge"],
                    optional_tools: ["search_knowledge"],
                    execution: BackgroundOneShot,
                    prompt: "Read the page and save a note.",
                ),
            ],
        )"#,
    )
    .unwrap();
    app.world_mut().spawn(manifest);
    app.update();

    let webview = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: RunWorkflowRequest {
            workflow_id: "knowledge_note_from_page".into(),
            target_url: Some("https://example.com/article".into()),
            selected_tools: vec![
                "browser_read_page".into(),
                "write_knowledge".into(),
                "search_knowledge".into(),
            ],
            extra_prompt: Some("Focus on benchmarks".into()),
        },
    });
    app.update();

    let starts: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<StartRequest>>()
        .drain()
        .collect();
    assert_eq!(starts.len(), 1);
    assert!(starts[0].prompt.contains("https://example.com/article"));
    assert!(starts[0].prompt.contains("search_knowledge"));
    assert!(starts[0].prompt.contains("Focus on benchmarks"));
    let run_id = starts[0].create.id.0.clone();

    let active = app
        .world_mut()
        .query::<&ActiveWorkflowRun>()
        .single(app.world())
        .unwrap()
        .0
        .clone()
        .expect("active workflow run");
    assert_eq!(active.run_id, run_id);
    assert_eq!(active.phase, "running");

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: OpenWorkflowSessionRequest {
            run_id: run_id.clone(),
        },
    });
    app.update();
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].url.contains(&run_id));

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: CancelWorkflowRunRequest { run_id },
    });
    app.update();
    let active = app
        .world_mut()
        .query::<&ActiveWorkflowRun>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    assert!(active.is_none());

    let manifests = [FeatureManifest::try_from(
        r#"(
            workflows: [
                (
                    id: "knowledge_note_from_page",
                    slash: "note",
                    title: "Take note from page",
                    surfaces: [SlashCommand],
                    default_tools: ["browser_read_page", "write_knowledge"],
                    prompt: "Read and save.",
                ),
            ],
        )"#,
    )
    .unwrap()];
    let expanded = String::try_from(WorkflowPrompt {
        manifests: manifests.iter(),
        raw: "/note keep quotes",
    })
    .unwrap();
    assert!(expanded.contains("Read and save."));
    assert!(expanded.contains("browser_read_page, write_knowledge"));
    assert!(expanded.contains("keep quotes"));
    assert!(
        String::try_from(WorkflowPrompt {
            manifests: manifests.iter(),
            raw: "/unknown",
        })
        .is_err()
    );
}

#[test]
fn workflow_run_survives_initial_idle_and_cancel_stops_session_and_clears_queue() {
    let mut app = App::new();
    app.add_plugins((crate::QueuePlugin, WorkflowRunPlugin));
    app.update();

    let webview = app.world_mut().spawn_empty().id();
    let session_id = SessionId("wf-cancel".into());
    let session_entity = app
        .world_mut()
        .spawn((Session, session_id.clone(), RunState::Idle))
        .id();
    app.world_mut().spawn(WorkflowRun {
        run_id: session_id.0.clone(),
        workflow_id: "wf".into(),
        title: "WF".into(),
        session_url: "vmux://sessions/wf-cancel".into(),
        started: false,
    });
    let _ = app
        .world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session_entity, "initial prompt".into(), Vec::new(), true);
        });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        1
    );
    assert!(
        app.world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .is_some()
    );

    *app.world_mut().get_mut::<RunState>(session_entity).unwrap() = RunState::Streaming;
    app.update();
    *app.world_mut().get_mut::<RunState>(session_entity).unwrap() = RunState::Idle;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        1
    );

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: CancelWorkflowRunRequest {
            run_id: session_id.0.clone(),
        },
    });
    app.update();

    let canceled: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ServiceRequest>>()
        .drain()
        .collect();
    assert!(canceled.iter().any(|request| matches!(
        &request.0,
        ClientMessage::Shared(SharedMessage::AgentCancel { sid }) if sid == &session_id.0
    )));
    let queue_empty = app
        .world_mut()
        .run_system_once(move |queues: QueuedPrompts| queues.empty(session_entity))
        .unwrap();
    assert!(queue_empty);
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn workflow_run_despawns_on_idle_after_streaming_or_on_error() {
    let mut app = App::new();
    app.add_plugins((crate::QueuePlugin, WorkflowRunPlugin));
    app.update();

    let first_id = SessionId("wf-done".into());
    let first_session = app
        .world_mut()
        .spawn((Session, first_id.clone(), RunState::Idle))
        .id();
    app.world_mut().spawn(WorkflowRun {
        run_id: first_id.0.clone(),
        workflow_id: "wf".into(),
        title: "WF".into(),
        session_url: "vmux://sessions/wf-done".into(),
        started: false,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        1
    );

    *app.world_mut().get_mut::<RunState>(first_session).unwrap() = RunState::Streaming;
    app.update();
    *app.world_mut().get_mut::<RunState>(first_session).unwrap() = RunState::Idle;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        0
    );

    let err_id = SessionId("wf-err".into());
    app.world_mut()
        .spawn((Session, err_id.clone(), RunState::Errored));
    app.world_mut().spawn(WorkflowRun {
        run_id: err_id.0.clone(),
        workflow_id: "wf".into(),
        title: "WF".into(),
        session_url: "vmux://sessions/wf-err".into(),
        started: false,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn workflow_run_despawns_when_started_session_disappears_or_creation_fails() {
    let mut app = App::new();
    app.add_plugins((crate::QueuePlugin, WorkflowRunPlugin));
    app.update();

    let gone_id = SessionId("wf-gone".into());
    let gone_session = app
        .world_mut()
        .spawn((Session, gone_id.clone(), RunState::Streaming))
        .id();
    let gone_run = app
        .world_mut()
        .spawn(WorkflowRun {
            run_id: gone_id.0.clone(),
            workflow_id: "wf".into(),
            title: "WF".into(),
            session_url: "vmux://sessions/wf-gone".into(),
            started: false,
        })
        .id();
    app.update();
    assert_eq!(
        app.world()
            .get::<SessionWorkflowRuns>(gone_session)
            .unwrap()
            .0,
        vec![gone_run]
    );
    assert!(
        app.world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .is_some()
    );

    app.world_mut().despawn(gone_session);
    assert!(app.world().get_entity(gone_run).is_err());
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        0
    );
    assert!(
        app.world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .is_none()
    );

    let failed_id = SessionId("wf-failed".into());
    let mut failed_start = StartRequest::from((
        "prompt".into(),
        PathBuf::from("."),
        AgentId("claude".into()),
        PageOpenTarget::NewStack,
        Vec::new(),
    ));
    failed_start.create.operation_id = Some(format!("session.create:{}", failed_id.0));
    failed_start.create.id = failed_id.clone();
    app.world_mut()
        .spawn((PendingStart(failed_start), OperationState::Failed));
    app.world_mut().spawn(WorkflowRun {
        run_id: failed_id.0.clone(),
        workflow_id: "wf".into(),
        title: "WF".into(),
        session_url: "vmux://sessions/wf-failed".into(),
        started: false,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&WorkflowRun>()
            .iter(app.world())
            .count(),
        0
    );
    assert!(
        app.world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .is_none()
    );
}
