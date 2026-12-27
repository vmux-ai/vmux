use bevy_app::{App, AppExit, Last};
use bevy_ecs::prelude::{MessageReader, ResMut, Resource};
use vmux_api::protocol::ClientMessage;
use vmux_ecs::service::{ServiceConnected, ServiceRequest};
use vmux_tui_dom::{TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiPlugin, TuiTerminalInput};

use super::*;

#[derive(Resource, Default)]
struct CapturedRequests(Vec<ClientMessage>);

fn capture_requests(
    mut reader: MessageReader<ServiceRequest>,
    mut captured: ResMut<CapturedRequests>,
) {
    for request in reader.read() {
        captured.0.push(request.0.clone());
    }
}

#[test]
fn sessions_route_registers_permissions_under_sessions_url() {
    let mut app = App::new();
    app.init_resource::<CapturedRequests>()
        .add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_feature::RegistryPlugin,
            vmux_job::JobsPlugin,
            TuiPlugin::headless(100, 30),
        ))
        .add_systems(Last, capture_requests);
    app.world_mut().spawn(ServiceConnected);

    let workspace = vmux_test::TestTempDir::new("vmux-tui-page-host").unwrap();
    let init = StartInitRequest {
        workspace: workspace.path().to_string_lossy().into_owned(),
        agent: Some("claude".to_string()),
        ..StartInitRequest::default()
    };
    PageLaunch::for_test(SESSIONS_PAGE_URL, Some(init), false)
        .configure(&mut app)
        .expect("sessions route should configure");

    for _ in 0..4 {
        app.update();
    }
    let requests = std::mem::take(&mut app.world_mut().resource_mut::<CapturedRequests>().0);
    assert!(
        requests.iter().any(|msg| matches!(
            msg,
            ClientMessage::ListAcpSessions { agent_id, .. } if agent_id == "claude"
        )),
        "expected StartInitRequest on vmux://sessions/ to pass permissions, got: {requests:?}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            TuiKeyCode::Char('c'),
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )));
    let mut exited = None;
    for _ in 0..4 {
        app.update();
        if let Some(exit) = app.should_exit() {
            exited = Some(exit);
            break;
        }
    }
    assert_eq!(
        exited,
        Some(AppExit::Success),
        "expected StartExitRequest on vmux://sessions/ to pass permissions"
    );
}

#[test]
fn scriptable_start_formats_plain_stdout_without_tty_or_json() {
    let init = StartInitRequest {
        workspace: "/work/pulse-api".to_string(),
        agent: Some("claude".to_string()),
        model: Some("sonnet".to_string()),
        mode: None,
        resume: None,
        resume_latest: true,
        initial_prompt: Some("Fix failing tests".to_string()),
    };
    let output = crate::cli::StartCliSummary(&init).format();
    assert!(output.contains("workspace: /work/pulse-api"));
    assert!(output.contains("agent: claude"));
    assert!(output.contains("resume: latest"));
    assert!(output.contains("prompt: Fix failing tests"));
    assert!(output.contains("vmux tui start"));
    assert!(!output.trim_start().starts_with('{'));
}

#[test]
fn git_route_derives_title_and_least_privilege_permissions_from_feature_manifest() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 30),
    ));
    let url = "git:///tmp/repo";
    let page = PageLaunch::for_test(url, None, false)
        .configure(&mut app)
        .expect("git route should configure");

    let title = app
        .world()
        .get::<vmux_ecs::PageMetadata>(page)
        .expect("page metadata")
        .title
        .clone();
    assert_eq!(title, "Git");

    let permissions: Vec<UiEventPermissions> = {
        let world = app.world_mut();
        let mut query = world.query::<&UiEventPermissions>();
        query.iter(world).copied().collect()
    };
    assert!(
        vmux_api::page::UiPermissionQuery::new(url, vmux_git::state::GitUiState::PERMISSION)
            .allowed_by(&permissions)
    );
    assert!(
        vmux_api::page::UiPermissionQuery::new(url, vmux_git::event::GitStageRequest::PERMISSION)
            .allowed_by(&permissions)
    );
    assert!(
        vmux_api::page::UiPermissionQuery::new(
            url,
            vmux_git::event::RepositorySummaryRequest::PERMISSION,
        )
        .allowed_by(&permissions)
    );
    assert!(
        !vmux_api::page::UiPermissionQuery::new(
            url,
            vmux_git::event::FileGitBranchesRequest::PERMISSION,
        )
        .allowed_by(&permissions),
        "git:// must not receive editor-only permissions excluded from git vmux.ron"
    );
    assert!(
        !vmux_api::page::UiPermissionQuery::new(url, StartInitRequest::PERMISSION)
            .allowed_by(&permissions),
        "git:// must not receive Start page permissions"
    );
}

#[test]
fn workspace_route_scopes_permissions_to_its_own_plugin() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::time::TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 30),
    ));
    PageLaunch::for_test(EDITOR_PAGE_URL, None, false)
        .configure(&mut app)
        .expect("editor route should configure");

    let permissions: Vec<UiEventPermissions> = {
        let world = app.world_mut();
        let mut query = world.query::<&UiEventPermissions>();
        query.iter(world).copied().collect()
    };
    assert!(
        vmux_api::page::UiPermissionQuery::new(
            EDITOR_PAGE_URL,
            crate::workspace_tui::contract::EditorTuiKeyRequest::PERMISSION,
        )
        .allowed_by(&permissions)
    );
    assert!(
        !vmux_api::page::UiPermissionQuery::new(
            EDITOR_PAGE_URL,
            crate::workspace_tui::contract::ContainersTuiKeyRequest::PERMISSION,
        )
        .allowed_by(&permissions),
        "editor page must not receive sibling workspace page permissions"
    );
    assert!(
        !vmux_api::page::UiPermissionQuery::new(
            EDITOR_PAGE_URL,
            vmux_git::event::GitStageRequest::PERMISSION,
        )
        .allowed_by(&permissions),
        "editor page must not receive git permissions"
    );
}
