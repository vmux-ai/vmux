use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::git::Repository;
use vmux_app::git::worktree::{CheckoutInfo, InitCheckout, InitialSnapshot, RepoInfo};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("demo-git");
    std::fs::create_dir_all(&root).unwrap();
    let checkout = CheckoutInfo::try_from(InitCheckout(&root)).unwrap();
    std::fs::write(root.join("README.md"), "# Demo Git Repo\n").unwrap();
    <()>::try_from(InitialSnapshot(&checkout, "Initial commit")).unwrap();
    std::fs::write(root.join("notes.txt"), "untracked change\n").unwrap();

    let mut config = DesktopConfig {
        title: ("Vmux Git Inspector").into(),
        width: 760,
        height: 540,
        startup_page: Some(&GIT_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(GitDemoRepo {
            _temp: temp,
            root,
            snapshot: GitSnapshot {
                status: String::from("Loading repository snapshot..."),
                ..Default::default()
            },
            next_sequence: 0,
            applied_sequence: 0,
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            GitDemoPlugin,
        ))
        .run();
}

static GIT_PAGE: Page = Page {
    url: "app://feature-git/",
    component: GitInspectorPageView,
    title: "Git",
    permissions: &[GitInspectorUiState::PERMISSION, RefreshGitEvent::PERMISSION],
    ..Page::DEFAULT
};

struct GitDemoPlugin;

impl Plugin for GitDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobsPlugin,
            WorkerTaskPlugin::<InspectGitOutcome>::default(),
            UiPlugin::<GitInspectorUiState, RefreshGitEvent>::default(),
        ))
        .add_systems(Startup, request_initial_refresh)
        .add_observer(handle_refresh)
        .add_systems(
            Update,
            (apply_snapshot.in_set(JobSet::Apply), publish_git).chain(),
        );
    }
}

#[component]
fn GitInspectorPageView() -> Element {
    let binding = use_ui_state::<GitInspectorUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Git Inspector (vmux_git)" }
            p { class: "text-sm text-zinc-400", "{state.repo_name} @ {state.head_ref} — {state.status}" }
            button {
                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                onclick: move |_| {
                    let _ = send_ui_event(&RefreshGitEvent);
                },
                "Refresh"
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Local Branches" }
            ul { class: "divide-y divide-zinc-800 text-sm",
                for branch in state.branches {
                    li { class: "py-1.5", "{branch}" }
                }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Dirty Files" }
            ul { class: "divide-y divide-zinc-800 text-sm font-mono",
                for file in state.dirty_paths {
                    li { class: "py-1.5", "{file}" }
                }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Worktrees" }
            ul { class: "divide-y divide-zinc-800 text-sm font-mono",
                for wt in state.worktrees {
                    li { class: "py-1.5", "{wt}" }
                }
            }
        }
    }
}

fn spawn_inspect(
    repo: &mut GitDemoRepo,
    runtime: &WorkerRuntime,
    wake: Option<&JobWake>,
    commands: &mut Commands,
) {
    repo.next_sequence += 1;
    let sequence = repo.next_sequence;
    let root = repo.root.clone();
    let entity = commands
        .spawn(
            OperationBundle::try_new("git.inspect")
                .expect("valid operation kind")
                .running(),
        )
        .id();
    let _ = WorkerTaskSpawned::from((runtime, wake, commands, entity, Lane::Short, move |_| {
        inspect_git(root, sequence)
    }));
}

fn request_initial_refresh(
    mut repo: ResMut<GitDemoRepo>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    spawn_inspect(&mut repo, &runtime, wake.as_deref(), &mut commands);
}

fn handle_refresh(
    _trigger: On<UiEvent<RefreshGitEvent>>,
    mut repo: ResMut<GitDemoRepo>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    spawn_inspect(&mut repo, &runtime, wake.as_deref(), &mut commands);
}

fn apply_snapshot(
    finished: Query<
        (
            Entity,
            Option<&InspectGitOutcome>,
            Option<&WorkerTaskFailed<InspectGitOutcome>>,
        ),
        Or<(
            With<InspectGitOutcome>,
            With<WorkerTaskFailed<InspectGitOutcome>>,
        )>,
    >,
    mut repo: ResMut<GitDemoRepo>,
    mut commands: Commands,
) {
    for (entity, outcome, _failed) in &finished {
        if let Some(outcome) = outcome
            && outcome.sequence > repo.applied_sequence
        {
            repo.applied_sequence = outcome.sequence;
            match &outcome.snapshot {
                Ok(snapshot) => repo.snapshot = snapshot.clone(),
                Err(error) => {
                    repo.snapshot.status = format!("Inspection error: {error}");
                }
            }
        }
        commands.entity(entity).despawn();
    }
}

fn publish_git(
    repo: Res<GitDemoRepo>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<GitInspectorUiState>,
) {
    let snap = &repo.snapshot;
    writer.sync_all(
        pages,
        &GitInspectorUiState {
            repo_name: snap.repo_name.clone(),
            head_ref: snap.head_ref.clone(),
            branches: snap.branches.clone(),
            dirty_paths: snap.dirty_paths.clone(),
            worktrees: snap.worktrees.clone(),
            status: snap.status.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct GitInspectorUiState {
    repo_name: String,
    head_ref: String,
    branches: Vec<String>,
    dirty_paths: Vec<String>,
    worktrees: Vec<String>,
    status: String,
}

#[ui_event(Eq)]
struct RefreshGitEvent;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GitSnapshot {
    repo_name: String,
    head_ref: String,
    branches: Vec<String>,
    dirty_paths: Vec<String>,
    worktrees: Vec<String>,
    status: String,
}

#[derive(Component)]
struct InspectGitOutcome {
    sequence: u64,
    snapshot: std::result::Result<GitSnapshot, String>,
}

fn inspect_git(root: PathBuf, sequence: u64) -> InspectGitOutcome {
    let snapshot = (|| -> std::result::Result<GitSnapshot, String> {
        let checkout = CheckoutInfo::try_from(root.as_path())
            .map_err(|error| format!("Not a git repository: {}", error.0))?;
        let repo = Repository::at(root.clone());
        let repo_name = RepoInfo::name_at(&root);
        let head_ref = String::try_from(&checkout).map_err(|error| error.0)?;
        let mut branches = Vec::<String>::try_from(&checkout).map_err(|error| error.0)?;
        branches.sort();
        let mut dirty_paths: Vec<String> = repo
            .dirty_paths()
            .map_err(|error| error.0)?
            .into_iter()
            .collect();
        dirty_paths.sort();
        let worktrees: Vec<String> = Vec::<PathBuf>::try_from(&checkout)
            .map_err(|error| error.0)?
            .into_iter()
            .map(|path| path.display().to_string())
            .collect();
        Ok(GitSnapshot {
            repo_name,
            head_ref,
            branches,
            dirty_paths,
            worktrees,
            status: String::from("Snapshot refreshed via WorkerTaskPlugin"),
        })
    })();
    InspectGitOutcome { sequence, snapshot }
}

#[derive(Resource)]
struct GitDemoRepo {
    _temp: tempfile::TempDir,
    root: PathBuf,
    snapshot: GitSnapshot,
    next_sequence: u64,
    applied_sequence: u64,
}
