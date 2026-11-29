use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use vmux_app::api::team::{TeamAgentSubtitle, TeamMemberRow};
use vmux_app::prelude::*;
use vmux_app::team::{Members, RosterPlugin, Team};

#[derive(
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
    Serialize,
    Deserialize,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
)]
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

fn on_add_agent(trigger: On<UiIpcInput<AddAgentEvent>>, mut state: ResMut<TeamDemoState>) {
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

fn on_clear_agents(_trigger: On<UiIpcInput<ClearAgentsEvent>>, mut state: ResMut<TeamDemoState>) {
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

fn publish_team(
    state: Res<TeamDemoState>,
    teams: Query<&Team>,
    changed_teams: Query<(), Changed<Team>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<TeamDemoUiState>,
) {
    if !state.is_changed() && changed_teams.is_empty() && updated_pages.is_empty() {
        return;
    }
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

    for page in &pages {
        writer.push(
            page,
            TeamDemoUiState {
                member_count,
                agents: agents.clone(),
                status: state.status.clone(),
            },
        );
    }
}

#[component]
fn TeamPageView() -> Element {
    let binding = use_ui_state::<TeamDemoUiState>();
    let state = binding.state.read().clone();
    let mut name_draft = use_signal(String::new);
    let mut title_draft = use_signal(String::new);
    rsx! {
        div { class: "root",
            h1 { "Vmux Team Roster (vmux_team)" }
            p { class: "meta", "Members: {state.member_count} | Agents: {state.agents.len()} — {state.status}" }
            div { class: "row",
                input {
                    value: "{name_draft}",
                    placeholder: "Agent name (e.g. Gemini)",
                    oninput: move |event| name_draft.set(event.value()),
                }
                input {
                    value: "{title_draft}",
                    placeholder: "Current task title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                button {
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
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearAgentsEvent);
                    },
                    "Clear Agents"
                }
            }
            ul {
                for agent in state.agents.iter() {
                    li {
                        strong { "{agent.name}" }
                        if !agent.subtitle.is_empty() {
                            span { class: "meta", " — {agent.subtitle}" }
                        }
                        if !agent.sid.is_empty() {
                            span { class: "meta", " [{agent.sid}]" }
                        }
                    }
                }
            }
        }
    }
}

static TEAM_PAGE: Page = Page {
    permissions: &[
        TeamDemoUiState::PERMISSION,
        AddAgentEvent::PERMISSION,
        ClearAgentsEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-team/", TeamPageView).titled("Team")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}ul{list-style:none;padding:0;display:flex;flex-direction:column;gap:8px}li{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:10px 12px}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux Team Roster")
        .size(780, 520)
        .page(&TEAM_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            TeamDemoPlugin,
        ))
        .run();
}
