use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::acp::{ApprovalPlugin, Grant, Grants, PendingScope, Remember, Scoped};
use vmux_app::ecs::Cwd;
use vmux_app::prelude::*;
use vmux_app::session::{AgentId, Session};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch an interactive demo for remembering and checking ACP tool approval grants.
    let mut config = DesktopConfig {
        title: ("Vmux ACP Tool Approvals").into(),
        width: 780,
        height: 460,
        startup_page: Some(&ACP_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            AcpDemoPlugin,
        ))
        .run();
}

static ACP_PAGE: Page = Page {
    url: "app://feature-acp/",
    component: AcpPageView,
    title: "ACP Approvals",
    permissions: &[
        AcpDemoUiState::PERMISSION,
        GrantToolEvent::PERMISSION,
        CheckToolEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Wires ApprovalPlugin with a seeded session and UI grant/check controls.
struct AcpDemoPlugin;

impl Plugin for AcpDemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AcpDemoState {
            session: None,
            workspace: PathBuf::from("/workspace/demo-repo"),
            checked_tool: String::from("read_file"),
            status: String::from("Ready — grant or check ACP tool approvals"),
            pending_grant: Some(String::from("read_file")),
        })
        .add_plugins((
            ApprovalPlugin,
            UiPlugin::<AcpDemoUiState, (GrantToolEvent, CheckToolEvent)>::default(),
        ))
        .add_systems(Startup, seed_session)
        .add_observer(on_grant_tool)
        .add_observer(on_check_tool)
        .add_systems(
            Update,
            (flush_grant, resolve_scope_requests, publish_acp).chain(),
        );
    }
}

#[component]
fn AcpPageView() -> Element {
    let binding = use_ui_state::<AcpDemoUiState>();
    let state = binding.state.read().clone();
    let mut tool_draft = use_signal(|| String::from("shell.exec"));
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux ACP Tool Approvals (vmux_agent)" }
            div { class: "space-y-1 text-sm text-zinc-400",
                p { "Agent: {state.agent} | Workspace: {state.workspace}" }
                p { "{state.status}" }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-1 text-sm",
                p { "Active Grants: ", strong { class: "text-zinc-50", "{state.grant_count}" } }
                p { "Tool '", strong { class: "text-zinc-50", "{state.checked_tool}" }, "' allowed: ", strong { class: "text-zinc-50", "{state.checked_allowed}" } }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{tool_draft}",
                    placeholder: "Tool name (e.g. shell.exec, write_file)",
                    oninput: move |event| tool_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&GrantToolEvent { tool: tool_draft() });
                    },
                    "Remember Grant"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-4 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&CheckToolEvent { tool: tool_draft() });
                    },
                    "Check Allowed"
                }
            }
        }
    }
}

fn seed_session(mut state: ResMut<AcpDemoState>, mut commands: Commands) {
    let session = commands
        .spawn((
            Session,
            AgentId(String::from("claude")),
            Cwd(state.workspace.clone()),
        ))
        .id();
    state.session = Some(session);
}

fn on_grant_tool(trigger: On<UiEvent<GrantToolEvent>>, mut state: ResMut<AcpDemoState>) {
    let tool = trigger.event().tool.trim();
    if !tool.is_empty() {
        state.pending_grant = Some(tool.to_string());
    }
}

fn on_check_tool(trigger: On<UiEvent<CheckToolEvent>>, mut state: ResMut<AcpDemoState>) {
    let tool = trigger.event().tool.trim();
    if !tool.is_empty() {
        state.checked_tool = tool.to_string();
        state.status = format!("Checked tool key: {}", Grant::key(tool));
    }
}

// Emits Remember once the active grant file and session entity are ready.
fn flush_grant(
    mut state: ResMut<AcpDemoState>,
    grants: Grants,
    mut writer: MessageWriter<Remember>,
) {
    let Some(tool) = state.pending_grant.take() else {
        return;
    };
    let (Some(file), Some(session)) = (grants.active(), state.session) else {
        state.pending_grant = Some(tool);
        return;
    };
    writer.write(Remember {
        file,
        session,
        agent: AgentId(String::from("claude")),
        cwd: Cwd(state.workspace.clone()),
        tool: tool.clone(),
    });
    state.checked_tool = tool.clone();
    state.status = format!("Requested approval grant for '{tool}'");
}

// Answers PendingScope queries with the demo repository directory.
fn resolve_scope_requests(
    state: Res<AcpDemoState>,
    pending: Query<(Entity, &PendingScope), Added<PendingScope>>,
    mut writer: MessageWriter<Scoped>,
) {
    for (operation, request) in &pending {
        if state.session == Some(request.session) {
            writer.write(Scoped {
                operation,
                repository: Some(state.workspace.clone()),
                directory: Some(state.workspace.clone()),
            });
        }
    }
}

fn publish_acp(
    state: Res<AcpDemoState>,
    grants: Grants,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<AcpDemoUiState>,
) {
    let (grant_count, checked_allowed) = match state.session {
        Some(session) => (
            grants.count(session),
            grants.allows(session, &state.checked_tool),
        ),
        None => (0, false),
    };
    writer.sync_all(
        pages,
        &AcpDemoUiState {
            agent: String::from("claude"),
            workspace: state.workspace.display().to_string(),
            grant_count,
            checked_tool: state.checked_tool.clone(),
            checked_allowed,
            status: state.status.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct AcpDemoUiState {
    agent: String,
    workspace: String,
    grant_count: u32,
    checked_tool: String,
    checked_allowed: bool,
    status: String,
}

#[ui_event(Eq)]
struct GrantToolEvent {
    tool: String,
}

#[ui_event(Eq)]
struct CheckToolEvent {
    tool: String,
}

#[derive(Resource)]
struct AcpDemoState {
    session: Option<Entity>,
    workspace: PathBuf,
    checked_tool: String,
    status: String,
    pending_grant: Option<String>,
}
