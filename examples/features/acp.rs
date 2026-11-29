use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::acp::{ApprovalPlugin, Grant, Grants, Remember, ScopeRequest, Scoped};
use vmux_app::ecs::Cwd;
use vmux_app::prelude::*;
use vmux_app::session::{AgentId, Session};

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

fn on_grant_tool(trigger: On<UiIpcInput<GrantToolEvent>>, mut state: ResMut<AcpDemoState>) {
    let tool = trigger.event().tool.trim();
    if !tool.is_empty() {
        state.pending_grant = Some(tool.to_string());
    }
}

fn on_check_tool(trigger: On<UiIpcInput<CheckToolEvent>>, mut state: ResMut<AcpDemoState>) {
    let tool = trigger.event().tool.trim();
    if !tool.is_empty() {
        state.checked_tool = tool.to_string();
        state.status = format!("Checked tool key: {}", Grant::key(tool));
    }
}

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

fn resolve_scope_requests(
    state: Res<AcpDemoState>,
    pending: Query<(Entity, &ScopeRequest), Added<ScopeRequest>>,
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

type ReadyOrUpdatedPages<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<HostedPage>,
        With<UiIpcReady>,
        Or<(
            Added<UiIpcReady>,
            Changed<UiIpcGeneration>,
            Changed<UiIpcNavigationRevision>,
            Changed<UiIpcEpoch>,
        )>,
    ),
>;

#[derive(Resource, Default)]
struct LastAcpProjection(Option<AcpDemoUiState>);

fn publish_acp(
    state: Res<AcpDemoState>,
    grants: Grants,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut last: ResMut<LastAcpProjection>,
    mut writer: UiStateWriter<AcpDemoUiState>,
) {
    let (grant_count, checked_allowed) = match state.session {
        Some(session) => (
            grants.count(session),
            grants.allows(session, &state.checked_tool),
        ),
        None => (0, false),
    };
    let next = AcpDemoUiState {
        agent: String::from("claude"),
        workspace: state.workspace.display().to_string(),
        grant_count,
        checked_tool: state.checked_tool.clone(),
        checked_allowed,
        status: state.status.clone(),
    };
    if last.0.as_ref() == Some(&next) && updated_pages.is_empty() {
        return;
    }
    last.0 = Some(next.clone());
    for page in &pages {
        writer.push(page, next.clone());
    }
}

#[component]
fn AcpPageView() -> Element {
    let binding = use_ui_state::<AcpDemoUiState>();
    let state = binding.state.read().clone();
    let mut tool_draft = use_signal(|| String::from("shell.exec"));
    rsx! {
        div { class: "root",
            h1 { "Vmux ACP Tool Approvals (vmux_acp)" }
            p { class: "meta", "Agent: {state.agent} | Workspace: {state.workspace}" }
            p { class: "meta", "{state.status}" }
            div { class: "card",
                p { "Active Grants: ", strong { "{state.grant_count}" } }
                p { "Tool '", strong { "{state.checked_tool}" }, "' allowed: ", strong { "{state.checked_allowed}" } }
            }
            div { class: "row",
                input {
                    value: "{tool_draft}",
                    placeholder: "Tool name (e.g. shell.exec, write_file)",
                    oninput: move |event| tool_draft.set(event.value()),
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&GrantToolEvent { tool: tool_draft() });
                    },
                    "Remember Grant"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&CheckToolEvent { tool: tool_draft() });
                    },
                    "Check Allowed"
                }
            }
        }
    }
}

static ACP_PAGE: Page = Page {
    permissions: &[
        AcpDemoUiState::PERMISSION,
        GrantToolEvent::PERMISSION,
        CheckToolEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-acp/", AcpPageView).titled("ACP Approvals")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.card{background:#181b22;border:1px solid #1f2937;border-radius:10px;padding:16px;margin:12px 0}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux ACP Tool Approvals")
        .size(780, 460)
        .page(&ACP_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .init_resource::<LastAcpProjection>()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            AcpDemoPlugin,
        ))
        .run();
}
