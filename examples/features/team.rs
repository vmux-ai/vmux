use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::api::team::{TeamAgentSubtitle, TeamMemberRow};
use vmux_app::prelude::*;
use vmux_app::team::{Members, RosterPlugin, Team};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a team roster demo powered by RosterPlugin.
    let mut config = DesktopConfig {
        title: ("Vmux Team Roster").into(),
        width: 780,
        height: 520,
        startup_page: Some(&TEAM_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            TeamDemoPlugin,
        ))
        .run();
}

static TEAM_PAGE: Page = Page {
    url: "app://feature-team/",
    component: TeamPageView,
    title: "Team",
    permissions: &[
        TeamDemoUiState::PERMISSION,
        AddAgentEvent::PERMISSION,
        ClearAgentsEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Seeds initial members and pushes roster mutations into RosterPlugin.
struct TeamDemoPlugin;

impl Plugin for TeamDemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(TeamDemoState {
            members: vec![
                TeamMemberRow {
                    name: String::from("You"),
                    is_user: true,
                    ..TeamMemberRow::default()
                },
                TeamMemberRow {
                    name: String::from("Claude"),
                    title: String::from("Architecture review"),
                    ..TeamMemberRow::default()
                },
                TeamMemberRow {
                    name: String::from("Codex"),
                    title: String::from("Writing unit tests"),
                    sid: String::from("sess-42"),
                    ..TeamMemberRow::default()
                },
            ],
            dirty: true,
            status: String::from("Seeded team roster through RosterPlugin"),
        })
        .add_plugins((
            RosterPlugin,
            UiPlugin::<TeamDemoUiState, (AddAgentEvent, ClearAgentsEvent)>::default(),
        ))
        .add_observer(on_add_agent)
        .add_observer(on_clear_agents)
        .add_systems(Update, (push_members, publish_team).chain());
    }
}

#[component]
fn TeamPageView() -> Element {
    let binding = use_ui_state::<TeamDemoUiState>();
    let state = binding.state.read().clone();
    let mut name_draft = use_signal(String::new);
    let mut title_draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Team Roster (vmux_team)" }
            p { class: "text-sm text-zinc-400", "Members: {state.member_count} | Agents: {state.agents.len()} — {state.status}" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{name_draft}",
                    placeholder: "Agent name (e.g. Gemini)",
                    oninput: move |event| name_draft.set(event.value()),
                }
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{title_draft}",
                    placeholder: "Current task title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AddAgentEvent {
                            name: name_draft(),
                            title: title_draft(),
                        });
                        name_draft.set(String::new());
                        title_draft.set(String::new());
                    },
                    "Add Agent"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-4 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearAgentsEvent);
                    },
                    "Clear Agents"
                }
            }
            ul { class: "space-y-2",
                for agent in state.agents.iter() {
                    li { class: "rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2.5 text-sm",
                        strong { class: "font-medium text-zinc-100", "{agent.name}" }
                        if !agent.subtitle.is_empty() {
                            span { class: "text-zinc-400", " — {agent.subtitle}" }
                        }
                        if !agent.sid.is_empty() {
                            span { class: "text-xs font-mono text-zinc-500", " [{agent.sid}]" }
                        }
                    }
                }
            }
        }
    }
}

fn on_add_agent(trigger: On<UiEvent<AddAgentEvent>>, mut state: ResMut<TeamDemoState>) {
    let name = trigger.event().name.trim();
    if name.is_empty() {
        return;
    }
    let title = trigger.event().title.trim().to_string();
    state.members.push(TeamMemberRow {
        name: name.to_string(),
        title,
        ..TeamMemberRow::default()
    });
    state.dirty = true;
    state.status = format!("Added agent {name}");
}

fn on_clear_agents(_trigger: On<UiEvent<ClearAgentsEvent>>, mut state: ResMut<TeamDemoState>) {
    state.members.retain(|member| member.is_user);
    state.dirty = true;
    state.status = String::from("Cleared agent roster");
}

fn push_members(mut state: ResMut<TeamDemoState>, mut writer: MessageWriter<Members>) {
    if !state.dirty {
        return;
    }
    state.dirty = false;
    writer.write(Members(state.members.clone()));
}

fn publish_team(
    state: Res<TeamDemoState>,
    teams: Query<&Team>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<TeamDemoUiState>,
) {
    let (member_count, agents) = match teams.single() {
        Ok(team) => {
            let agents = team
                .0
                .agents
                .iter()
                .map(|entry| {
                    let subtitle = match &entry.subtitle {
                        TeamAgentSubtitle::Title(text) => text.clone(),
                        TeamAgentSubtitle::Role => String::from("(role)"),
                        TeamAgentSubtitle::None => String::new(),
                    };
                    RosterAgentView {
                        name: entry.member.name.clone(),
                        subtitle,
                        sid: entry.member.sid.clone(),
                    }
                })
                .collect();
            (team.0.members.len(), agents)
        }
        Err(_) => (0, Vec::new()),
    };

    writer.sync_all(
        pages,
        &TeamDemoUiState {
            member_count,
            agents,
            status: state.status.clone(),
        },
    );
}

#[contract(Default, Eq)]
struct RosterAgentView {
    name: String,
    subtitle: String,
    sid: String,
}

#[ui_state(Default, Eq)]
struct TeamDemoUiState {
    member_count: usize,
    agents: Vec<RosterAgentView>,
    status: String,
}

#[ui_event(Eq)]
struct AddAgentEvent {
    name: String,
    title: String,
}

#[ui_event(Eq)]
struct ClearAgentsEvent;

#[derive(Resource)]
struct TeamDemoState {
    members: Vec<TeamMemberRow>,
    dirty: bool,
    status: String,
}
