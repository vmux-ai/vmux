use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_app::session::{
    AgentId, CreateRequest, PromptQueue, QueuePlugin, QueuedPromptReads, QueuedPrompts, Session,
    SessionDomainPlugin, SessionId, Stage, StageChangeRequest, StageId,
};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a session lifecycle and prompt-queue demo using SessionDomainPlugin + QueuePlugin.
    let mut config = DesktopConfig {
        title: ("Vmux Sessions").into(),
        width: 760,
        height: 520,
        startup_page: Some(&SESSIONS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            SessionDomainPlugin,
            QueuePlugin,
            SessionDemoPlugin,
        ))
        .run();
}

static SESSIONS_PAGE: Page = Page {
    url: "app://feature-session/",
    component: SessionsPageView,
    title: "Sessions",
    permissions: &[
        SessionsUiState::PERMISSION,
        CreateSessionEvent::PERMISSION,
        AdvanceStageEvent::PERMISSION,
        EnqueuePromptEvent::PERMISSION,
        PopPromptEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Seeds an initial session and maps UI actions to session creation, stages, and queues.
struct SessionDemoPlugin;

impl Plugin for SessionDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            SessionsUiState,
            (
                CreateSessionEvent,
                AdvanceStageEvent,
                EnqueuePromptEvent,
                PopPromptEvent,
            ),
        >::default())
            .add_systems(Startup, seed_session)
            .add_observer(handle_create)
            .add_observer(handle_stage)
            .add_observer(handle_enqueue)
            .add_observer(handle_pop)
            .add_systems(Update, (attach_queues, publish_sessions).chain());
    }
}

#[component]
fn SessionsPageView() -> Element {
    let binding = use_ui_state::<SessionsUiState>();
    let state = binding.state.read().clone();
    let mut session_name = use_signal(String::new);
    let mut prompt_draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Sessions & Queue (vmux_session)" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{session_name}",
                    placeholder: "New session title",
                    oninput: move |event| session_name.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let name = session_name();
                        if !name.trim().is_empty() {
                            let _ = send_ui_event(&CreateSessionEvent { name });
                            session_name.set(String::new());
                        }
                    },
                    "New Session"
                }
            }
            input {
                class: "w-full rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                value: "{prompt_draft}",
                placeholder: "Prompt to enqueue",
                oninput: move |event| prompt_draft.set(event.value()),
            }
            div { class: "space-y-3",
                for session in state.sessions {
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                        div { class: "flex items-center justify-between",
                            strong { class: "text-sm font-semibold text-zinc-100", "{session.name}" }
                            span { class: "rounded-full bg-zinc-800 px-2.5 py-0.5 text-xs font-medium text-blue-300", "{session.stage}" }
                        }
                        div { class: "flex flex-wrap gap-2",
                            button {
                                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                                onclick: {
                                    let id = session.id.clone();
                                    let next = match session.stage.as_str() {
                                        "in_progress" => "in_review",
                                        "in_review" => "done",
                                        _ => "in_progress",
                                    }
                                    .to_string();
                                    move |_| {
                                        let _ = send_ui_event(&AdvanceStageEvent {
                                            id: id.clone(),
                                            stage: next.clone(),
                                        });
                                    }
                                },
                                "Next Stage"
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-100 cursor-pointer",
                                onclick: {
                                    let id = session.id.clone();
                                    move |_| {
                                        let prompt = prompt_draft();
                                        if !prompt.trim().is_empty() {
                                            let _ = send_ui_event(&EnqueuePromptEvent {
                                                id: id.clone(),
                                                prompt,
                                            });
                                            prompt_draft.set(String::new());
                                        }
                                    }
                                },
                                "Enqueue Prompt"
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-100 cursor-pointer",
                                onclick: {
                                    let id = session.id.clone();
                                    move |_| {
                                        let _ = send_ui_event(&PopPromptEvent { id: id.clone() });
                                    }
                                },
                                "Pop Prompt"
                            }
                        }
                        if !session.queued.is_empty() {
                            ul { class: "list-disc list-inside space-y-1 text-xs text-zinc-300",
                                for item in session.queued {
                                    li { "{item}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn seed_session(mut create: MessageWriter<CreateRequest>) {
    create.write(CreateRequest {
        name: "Decouple Feature Crates".into(),
        description: "Standalone vmux_session example".into(),
        cwd: PathBuf::from("/workspace/vmux"),
        agent: Some(AgentId("codex".into())),
        ..Default::default()
    });
}

// Ensures every newly spawned Session entity receives a PromptQueue component.
fn attach_queues(
    new_sessions: Query<Entity, (With<Session>, Without<PromptQueue>)>,
    mut commands: Commands,
) {
    for entity in &new_sessions {
        commands.entity(entity).insert(PromptQueue::default());
    }
}

fn handle_create(
    trigger: On<UiEvent<CreateSessionEvent>>,
    mut create: MessageWriter<CreateRequest>,
) {
    let name = trigger.event().name.trim();
    if name.is_empty() {
        return;
    }
    create.write(CreateRequest {
        name: name.into(),
        description: "Interactive session".into(),
        cwd: PathBuf::from("/workspace/vmux"),
        agent: Some(AgentId("codex".into())),
        ..Default::default()
    });
}

fn handle_stage(
    trigger: On<UiEvent<AdvanceStageEvent>>,
    mut stage_changes: MessageWriter<StageChangeRequest>,
) {
    let event = trigger.event();
    stage_changes.write(StageChangeRequest {
        id: SessionId(event.id.clone()),
        stage: StageId(event.stage.clone()),
    });
}

fn handle_enqueue(
    trigger: On<UiEvent<EnqueuePromptEvent>>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    mut queue: QueuedPrompts,
) {
    let event = trigger.event();
    let prompt = event.prompt.trim();
    if prompt.is_empty() {
        return;
    }
    let Some((entity, _)) = sessions.iter().find(|(_, id)| id.0 == event.id) else {
        return;
    };
    queue.enqueue(entity, prompt.to_string(), Vec::new(), false);
}

fn handle_pop(
    trigger: On<UiEvent<PopPromptEvent>>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    mut queue: QueuedPrompts,
) {
    let Some((entity, _)) = sessions.iter().find(|(_, id)| id.0 == trigger.event().id) else {
        return;
    };
    let _ = queue.take_next(entity);
}

fn publish_sessions(
    sessions: Query<(Entity, &SessionId, &Name, &Stage), With<Session>>,
    queues: QueuedPromptReads,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<SessionsUiState>,
) {
    let mut rows: Vec<SessionRow> = sessions
        .iter()
        .map(|(entity, id, name, stage)| SessionRow {
            id: id.0.clone(),
            name: name.as_str().to_string(),
            stage: stage.0.0.clone(),
            queued: queues
                .visible(entity)
                .into_iter()
                .map(|(_, text, _)| text.to_string())
                .collect(),
        })
        .collect();
    rows.sort_by(|left, right| left.name.cmp(&right.name));
    writer.sync_all(pages, &SessionsUiState { sessions: rows });
}

#[contract(Default, Eq)]
struct SessionRow {
    id: String,
    name: String,
    stage: String,
    queued: Vec<String>,
}

#[ui_state(Default, Eq)]
struct SessionsUiState {
    sessions: Vec<SessionRow>,
}

#[ui_event(Eq)]
struct CreateSessionEvent {
    name: String,
}

#[ui_event(Eq)]
struct AdvanceStageEvent {
    id: String,
    stage: String,
}

#[ui_event(Eq)]
struct EnqueuePromptEvent {
    id: String,
    prompt: String,
}

#[ui_event(Eq)]
struct PopPromptEvent {
    id: String,
}
