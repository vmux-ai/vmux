use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{OperationBundle, OperationCompleted, OperationState};
use vmux_app::job::{
    JobSet, JobWake, JobsPlugin, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskSpawned,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: WorkerTaskPlugin").into(),
        width: 740,
        height: 520,
        startup_page: Some(&JOBS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            JobsPlugin,
            WorkerTaskPlugin::<WordCountOutcome>::default(),
            JobsExamplePlugin,
        ))
        .run();
}

static JOBS_PAGE: Page = Page {
    url: "app://primitive-jobs/",
    component: JobsView,
    title: "Blocking Jobs",
    permissions: &[JobsUiState::PERMISSION, SubmitJobEvent::PERMISSION],
    ..Page::DEFAULT
};

struct JobsExamplePlugin;

impl Plugin for JobsExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<JobsUiState, SubmitJobEvent>::default())
            .insert_resource(NextJobId(1))
            .add_systems(Startup, seed_job)
            .add_observer(on_submit_job)
            .add_systems(
                Update,
                (apply_results.in_set(JobSet::Apply), publish_state).chain(),
            );
    }
}

#[component]
fn JobsView() -> Element {
    let binding = use_ui_state::<JobsUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "WorkerTaskPlugin<WordCountOutcome>" }
                p { class: "text-xs text-zinc-400",
                    "Runs blocking word-count tasks on the JobsPlugin thread pool via WorkerTaskSpawned and transitions each Operation entity to Succeeded in JobSet::Apply."
                }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "Enter text to count words on a worker thread",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let text = draft();
                        if !text.trim().is_empty() {
                            let _ = send_ui_event(&SubmitJobEvent { text });
                            draft.set(String::new());
                        }
                    },
                    "Run Job"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SubmitJobEvent {
                            text: "the quick brown fox jumps over the lazy dog".into(),
                        });
                    },
                    "Sample"
                }
            }
            div { class: "space-y-2",
                for job in state.jobs {
                    div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                        div { class: "space-y-0.5 min-w-0 pr-4",
                            div { class: "flex items-center gap-2",
                                span { class: "text-xs font-mono text-zinc-400", "#{job.id}" }
                                span { class: "text-sm text-zinc-100 truncate", "\"{job.text}\"" }
                            }
                            div { class: "text-xs font-mono text-zinc-500", "kind: text.word_count" }
                        }
                        div { class: "flex items-center gap-2 shrink-0",
                            if let Some(words) = job.words {
                                span { class: "rounded-full bg-zinc-800 border border-zinc-700 px-2.5 py-0.5 text-xs font-mono text-zinc-200",
                                    "{words} words"
                                }
                            }
                            span {
                                class: match job.state.as_str() {
                                    "Succeeded" => "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300",
                                    "Failed" => "rounded-full bg-red-600/25 border border-red-500/40 px-2.5 py-0.5 text-xs font-medium text-red-300",
                                    _ => "rounded-full bg-blue-600/25 border border-blue-500/40 px-2.5 py-0.5 text-xs font-medium text-blue-300",
                                },
                                "{job.state}"
                            }
                        }
                    }
                }
            }
        }
    }
}

fn spawn_word_count(
    commands: &mut Commands,
    runtime: &WorkerRuntime,
    wake: Option<&JobWake>,
    next_id: &mut NextJobId,
    text: String,
) {
    let id = next_id.0;
    next_id.0 += 1;
    let entity = commands
        .spawn((
            TrackedJob {
                id,
                text: text.clone(),
                words: None,
            },
            OperationBundle::try_new("text.word_count")
                .unwrap()
                .running(),
        ))
        .id();
    let _ = WorkerTaskSpawned::from((runtime, wake, commands, entity, Lane::Short, move |_| {
        WordCountOutcome(text.split_whitespace().count())
    }));
}

fn seed_job(
    mut next_id: ResMut<NextJobId>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    spawn_word_count(
        &mut commands,
        &runtime,
        wake.as_deref(),
        &mut next_id,
        "vmux framework runs blocking jobs in ecs".into(),
    );
}

fn on_submit_job(
    trigger: On<UiEvent<SubmitJobEvent>>,
    mut next_id: ResMut<NextJobId>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let text = trigger.event().text.trim();
    if !text.is_empty() {
        spawn_word_count(
            &mut commands,
            &runtime,
            wake.as_deref(),
            &mut next_id,
            text.to_string(),
        );
    }
}

type JobResultQuery<'a> = (
    Entity,
    &'a mut TrackedJob,
    Option<&'a WordCountOutcome>,
    Option<&'a WorkerTaskFailed<WordCountOutcome>>,
    &'a OperationState,
);

type JobResultFilter = Or<(
    With<WordCountOutcome>,
    With<WorkerTaskFailed<WordCountOutcome>>,
)>;

fn apply_results(mut results: Query<JobResultQuery<'_>, JobResultFilter>, mut commands: Commands) {
    for (entity, mut job, outcome, failed, state) in &mut results {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(WordCountOutcome, WorkerTaskFailed<WordCountOutcome>)>();
        match (outcome, failed) {
            (Some(count), _) => {
                job.words = Some(count.0 as u32);
                commands.trigger(OperationCompleted {
                    entity,
                    result: Ok(()),
                });
            }
            (None, Some(error)) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.error.to_string()),
                });
            }
            (None, None) => {}
        }
    }
}

fn publish_state(
    jobs: Query<(&TrackedJob, &OperationState)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<JobsUiState>,
) {
    let mut rows: Vec<JobRow> = jobs
        .iter()
        .map(|(job, state)| JobRow {
            id: job.id,
            text: job.text.clone(),
            words: job.words,
            state: format!("{state:?}"),
        })
        .collect();
    rows.sort_by_key(|row| row.id);
    writer.sync_all(pages, &JobsUiState { jobs: rows });
}

#[derive(Component)]
struct WordCountOutcome(usize);

#[derive(Component)]
struct TrackedJob {
    id: u32,
    text: String,
    words: Option<u32>,
}

#[derive(Resource)]
struct NextJobId(u32);

#[contract(Default, Eq)]
struct JobRow {
    id: u32,
    text: String,
    words: Option<u32>,
    state: String,
}

#[ui_state(Default, Eq)]
struct JobsUiState {
    jobs: Vec<JobRow>,
}

#[ui_event(Eq)]
struct SubmitJobEvent {
    text: String,
}
