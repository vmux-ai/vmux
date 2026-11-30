use super::*;
use vmux_ecs::EntityTarget;

#[test]
fn model_selection_emits_remembered_state_before_response() {
    let mut app = App::new();
    app.world_mut()
        .spawn(AcpSessionConfigRequestCounter::default());
    app.add_message::<AcpSetSessionConfigRequest>()
        .add_message::<SessionConfigSelectRequest>()
        .add_message::<RememberModel>()
        .add_message::<RememberMode>()
        .add_observer(select_model)
        .add_systems(Update, apply_session_selection);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s1".into()),
            AgentId("claude".into()),
            vmux_ecs::Cwd("/tmp".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
            AcpSessionConfigState {
                configs: vec![vmux_api::protocol::AcpSessionConfig {
                    config_id: Some("model".into()),
                    name: "Model".into(),
                    description: None,
                    category: Some("model".into()),
                    current_value: "default".into(),
                    values: vec![
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "default".into(),
                            name: "Default".into(),
                            description: None,
                            group: None,
                        },
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "fable".into(),
                            name: "Fable".into(),
                            description: None,
                            group: None,
                        },
                    ],
                }],
                pending: Vec::new(),
                initial: vec![crate::host::runtime::InitialAcpSessionConfig {
                    config_id: Some("model".into()),
                    value: "default".into(),
                }],
            },
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let webview = app.world_mut().spawn(ChildOf(stack)).id();

    app.world_mut().trigger(UiInput {
        webview,
        payload: SelectModel {
            model_id: "fable".into(),
        },
    });
    app.update();

    let state = app.world().get::<AcpSessionConfigState>(session).unwrap();
    let model = state.category("model").unwrap();
    assert_eq!(model.current_value, "default");
    assert_eq!(state.pending[0].request_id, 1);
    assert_eq!(state.pending[0].value, "fable");
    assert_eq!(state.display_name(model), "Fable");
    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<AcpSetSessionConfigRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].sid, "s1");
    assert_eq!(requests[0].request_id, 1);
    assert_eq!(requests[0].config_id.as_deref(), Some("model"));
    assert_eq!(requests[0].value, "fable");
    let remembered = app
        .world_mut()
        .resource_mut::<Messages<RememberModel>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(remembered.len(), 1);
    assert_eq!(remembered[0].agent_id, "claude");
    assert_eq!(remembered[0].model_id, "fable");

    app.world_mut().trigger(UiInput {
        webview,
        payload: SelectModel {
            model_id: "fable".into(),
        },
    });
    app.world_mut().trigger(UiInput {
        webview,
        payload: SelectModel {
            model_id: "missing".into(),
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<AcpSetSessionConfigRequest>>()
            .drain()
            .count(),
        0
    );
}

#[test]
fn mode_selection_updates_cached_state_before_response() {
    let mut app = App::new();
    app.world_mut()
        .spawn(AcpSessionConfigRequestCounter::default());
    app.add_message::<AcpSetSessionConfigRequest>()
        .add_message::<SessionConfigSelectRequest>()
        .add_message::<RememberModel>()
        .add_message::<RememberMode>()
        .add_observer(select_mode)
        .add_systems(Update, apply_session_selection);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s1".into()),
            AgentId("claude".into()),
            vmux_ecs::Cwd("/tmp".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
            AcpSessionConfigState {
                configs: vec![vmux_api::protocol::AcpSessionConfig {
                    config_id: None,
                    name: "Mode".into(),
                    description: None,
                    category: Some("mode".into()),
                    current_value: "ask".into(),
                    values: vec![
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "ask".into(),
                            name: "Ask".into(),
                            description: None,
                            group: None,
                        },
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "auto".into(),
                            name: "Auto Allow".into(),
                            description: None,
                            group: None,
                        },
                    ],
                }],
                pending: Vec::new(),
                initial: vec![crate::host::runtime::InitialAcpSessionConfig {
                    config_id: None,
                    value: "ask".into(),
                }],
            },
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let webview = app.world_mut().spawn(ChildOf(stack)).id();

    app.world_mut().trigger(UiInput {
        webview,
        payload: SelectMode {
            mode_id: "auto".into(),
        },
    });
    app.update();

    let state = app.world().get::<AcpSessionConfigState>(session).unwrap();
    let mode = state.category("mode").unwrap();
    assert_eq!(mode.current_value, "ask");
    assert_eq!(state.display_value(mode), "auto");
    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<AcpSetSessionConfigRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].sid, "s1");
    assert_eq!(requests[0].request_id, 1);
    assert_eq!(requests[0].config_id, None);
    assert_eq!(requests[0].value, "auto");
}

#[test]
fn acp_mode_catalog_remembers_the_session_agent_identity() {
    let mut app = App::new();
    app.add_message::<RememberModes>()
        .add_systems(Update, remember_mode_lists);
    app.world_mut().spawn((
        Session,
        SessionId("s1".into()),
        AgentId("codex-acp".into()),
        vmux_ecs::Cwd("/tmp".into()),
        vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
        AcpSessionConfigState {
            configs: vec![vmux_api::protocol::AcpSessionConfig {
                config_id: Some("mode".into()),
                name: "Mode".into(),
                description: None,
                category: Some("mode".into()),
                current_value: "agent".into(),
                values: vec![vmux_api::protocol::AcpSessionConfigValue {
                    value: "agent".into(),
                    name: "Agent".into(),
                    description: None,
                    group: None,
                }],
            }],
            pending: Vec::new(),
            initial: Vec::new(),
        },
    ));

    app.update();

    let remembered = app
        .world_mut()
        .resource_mut::<Messages<RememberModes>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(remembered.len(), 1);
    assert_eq!(remembered[0].agent_id, "codex-acp");
    assert_eq!(remembered[0].url, "vmux://sessions/inbox?agent=codex-acp");
    assert_eq!(remembered[0].selected, "agent");
}

#[test]
fn fresh_agent_session_applies_last_used_model() {
    let mut app = App::new();
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("agent-models.json"),
        r#"{"claude":{"url":"vmux://sessions/inbox?agent=claude","selected":"fable","models":[{"id":"fable","name":"Fable","description":""}]}}"#,
    ).unwrap();
    app.add_plugins((
        vmux_session::preferences::PreferencesPlugin,
        super::ConfigPlugin,
    ));
    app.world_mut()
        .write_message(vmux_session::preferences::ProfileRequested(
            directory.path().to_path_buf(),
        ));
    let stack = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s2".into()),
            AgentId("claude".into()),
            vmux_ecs::Cwd("/tmp".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
            AcpSessionConfigState {
                configs: vec![vmux_api::protocol::AcpSessionConfig {
                    config_id: Some("model".into()),
                    name: "Model".into(),
                    description: None,
                    category: Some("model".into()),
                    current_value: "default".into(),
                    values: vec![
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "default".into(),
                            name: "Default".into(),
                            description: None,
                            group: None,
                        },
                        vmux_api::protocol::AcpSessionConfigValue {
                            value: "fable".into(),
                            name: "Fable".into(),
                            description: None,
                            group: None,
                        },
                    ],
                }],
                pending: Vec::new(),
                initial: vec![crate::host::runtime::InitialAcpSessionConfig {
                    config_id: Some("model".into()),
                    value: "default".into(),
                }],
            },
        ))
        .id();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        app.update();
        let state = app.world().get::<AcpSessionConfigState>(stack).unwrap();
        if state.display_value(state.category("model").unwrap()) == "fable" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "stored model did not apply after loading"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    let state = app.world().get::<AcpSessionConfigState>(stack).unwrap();
    let model = state.category("model").unwrap();
    assert_eq!(state.display_value(model), "fable");
    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<AcpSetSessionConfigRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].sid, "s2");
    assert_eq!(requests[0].value, "fable");
}
