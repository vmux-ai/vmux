use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::git::GitRepository;
use vmux_app::git::worktree::{CheckoutInfo, RepoInfo};
use vmux_app::prelude::*;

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

#[derive(Clone)]
struct InspectGitJob {
    root: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GitSnapshot {
    repo_name: String,
    head_ref: String,
    branches: Vec<String>,
    dirty_paths: Vec<String>,
    worktrees: Vec<String>,
    status: String,
}

impl Job for InspectGitJob {
    type Output = GitSnapshot;

    fn run(self) -> Self::Output {
        let Ok(checkout) = CheckoutInfo::try_from(self.root.as_path()) else {
            return GitSnapshot {
                status: format!("Not a git repository: {}", self.root.display()),
                ..Default::default()
            };
        };
        let repo = GitRepository::at(self.root.clone());
        let repo_name = RepoInfo::name_at(&self.root);
        let head_ref = checkout.head_ref().unwrap_or_else(|_| String::from("HEAD"));
        let mut branches = checkout.local_branches().unwrap_or_default();
        branches.sort();
        let mut dirty_paths: Vec<String> =
            repo.dirty_paths().unwrap_or_default().into_iter().collect();
        dirty_paths.sort();
        let worktrees: Vec<String> = checkout
            .worktrees()
            .unwrap_or_default()
            .into_iter()
            .map(|path| path.display().to_string())
            .collect();
        GitSnapshot {
            repo_name,
            head_ref,
            branches,
            dirty_paths,
            worktrees,
            status: String::from("Snapshot refreshed via JobPlugin"),
        }
    }
}

#[derive(Resource)]
struct GitDemoRepo {
    _temp: tempfile::TempDir,
    root: PathBuf,
    snapshot: GitSnapshot,
}

struct GitDemoPlugin;

impl Plugin for GitDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobsPlugin,
            JobPlugin::<InspectGitJob>::default(),
            UiStatePlugin::<GitInspectorUiState>::default(),
            UiIpcEventPlugin::<RefreshGitEvent>::default(),
        ))
        .add_systems(Startup, request_initial_refresh)
        .add_observer(handle_refresh)
        .add_systems(
            Update,
            (apply_snapshot.in_set(JobSet::Apply), publish_git).chain(),
        );
    }
}

fn request_initial_refresh(repo: Res<GitDemoRepo>, mut commands: Commands) {
    commands.spawn((
        Operation::bundle("git.inspect").expect("valid operation kind"),
        JobRequest(InspectGitJob {
            root: repo.root.clone(),
        }),
    ));
}

fn handle_refresh(
    _trigger: On<UiIpcInput<RefreshGitEvent>>,
    repo: Res<GitDemoRepo>,
    mut commands: Commands,
) {
    commands.spawn((
        Operation::bundle("git.inspect").expect("valid operation kind"),
        JobRequest(InspectGitJob {
            root: repo.root.clone(),
        }),
    ));
}

fn apply_snapshot(
    finished: Query<(Entity, &JobResult<InspectGitJob>)>,
    mut repo: ResMut<GitDemoRepo>,
    mut commands: Commands,
) {
    for (entity, result) in &finished {
        if let Ok(snapshot) = &result.0 {
            repo.snapshot = snapshot.clone();
        }
        commands.entity(entity).despawn();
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

fn publish_git(
    repo: Res<GitDemoRepo>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<GitInspectorUiState>,
) {
    if !repo.is_changed() && updated_pages.is_empty() {
        return;
    }
    let snap = &repo.snapshot;
    for page in &pages {
        writer.push(
            page,
            GitInspectorUiState {
                repo_name: snap.repo_name.clone(),
                head_ref: snap.head_ref.clone(),
                branches: snap.branches.clone(),
                dirty_paths: snap.dirty_paths.clone(),
                worktrees: snap.worktrees.clone(),
                status: snap.status.clone(),
            },
        );
    }
}

#[component]
fn GitInspectorPageView() -> Element {
    let binding = use_ui_state::<GitInspectorUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "root",
            h1 { "Vmux Git Inspector (vmux_git)" }
            p { class: "meta", "{state.repo_name} @ {state.head_ref} — {state.status}" }
            button {
                onclick: move |_| {
                    let _ = send_ui_event(&RefreshGitEvent);
                },
                "Refresh"
            }
            h2 { "Local Branches" }
            ul {
                for branch in state.branches {
                    li { "{branch}" }
                }
            }
            h2 { "Dirty Files" }
            ul {
                for file in state.dirty_paths {
                    li { "{file}" }
                }
            }
            h2 { "Worktrees" }
            ul {
                for wt in state.worktrees {
                    li { "{wt}" }
                }
            }
        }
    }
}

static GIT_PAGE: Page = Page {
    permissions: &[
        GitInspectorUiState::PERMISSION,
        RefreshGitEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-git/", GitInspectorPageView).titled("Git")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer;margin-bottom:12px}ul{list-style:none;padding:0}li{padding:6px 0;border-bottom:1px solid #1f2937}.meta{color:#94a3b8}";

fn main() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("demo-git");
    std::fs::create_dir_all(&root).unwrap();
    let checkout = CheckoutInfo::initialize(&root).unwrap();
    std::fs::write(root.join("README.md"), "# Demo Git Repo\n").unwrap();
    checkout.ensure_initial_snapshot("Initial commit").unwrap();
    std::fs::write(root.join("notes.txt"), "untracked change\n").unwrap();

    let mut config = WindowHostConfig::new("Vmux Git Inspector")
        .size(760, 540)
        .page(&GIT_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .insert_resource(GitDemoRepo {
            _temp: temp,
            root,
            snapshot: GitSnapshot {
                status: String::from("Loading repository snapshot..."),
                ..Default::default()
            },
        })
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            GitDemoPlugin,
        ))
        .run();
}
