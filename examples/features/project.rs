use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::Ready;
use vmux_app::prelude::*;
use vmux_app::project::filesystem::FilesystemPlugin;
use vmux_app::project::{
    FormattedRoute, Id, PendingProjectSave, Project, Root, Saved, WriteCompleted,
};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Create a temp project root with a sample git repo and launch the Projects UI.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let repo_dir = root.join("demo-repo");
    std::fs::create_dir_all(repo_dir.join(".git")).unwrap();
    let initial_route = FormattedRoute::try_from(("vmux", root.as_path(), repo_dir.as_path()))
        .map(|route| route.0)
        .unwrap_or_default();

    let mut config = DesktopConfig {
        title: ("Vmux Projects").into(),
        width: 720,
        height: 480,
        startup_page: Some(&PROJECTS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    let workspace = DemoWorkspace {
        _temp: temp,
        root,
        repo_dir,
        status: format!("Ready (sample route: {initial_route})"),
        next_index: 0,
    };

    App::new()
        .insert_resource(workspace)
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            ProjectPlugin,
            FilesystemPlugin,
            ProjectDemoPlugin,
        ))
        .run();
}

static PROJECTS_PAGE: Page = Page {
    url: "app://feature-project/",
    component: ProjectsPageView,
    title: "Projects",
    permissions: &[
        ProjectsUiState::PERMISSION,
        RegisterProjectEvent::PERMISSION,
        RenameProjectEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Spawns a filesystem project Root and bridges UI register/rename events to PendingProjectSave.
struct ProjectDemoPlugin;

impl Plugin for ProjectDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            ProjectsUiState,
            (RegisterProjectEvent, RenameProjectEvent),
        >::default())
            .add_systems(Startup, spawn_root)
            .add_observer(handle_register)
            .add_observer(handle_rename)
            .add_systems(Update, (record_write_status, publish_projects).chain());
    }
}

#[component]
fn ProjectsPageView() -> Element {
    let binding = use_ui_state::<ProjectsUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Projects (vmux_project)" }
            p { class: "text-sm text-zinc-400", "Store ready: {state.ready} — {state.status}" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "Project name",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let name = draft();
                        if !name.trim().is_empty() {
                            let _ = send_ui_event(&RegisterProjectEvent { name });
                            draft.set(String::new());
                        }
                    },
                    "Register"
                }
            }
            ul { class: "divide-y divide-zinc-800",
                for row in state.projects {
                    li { class: "flex items-center justify-between py-2.5",
                        span { class: "text-sm", "{row.name} ({row.url}) rev {row.revision}" }
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                            onclick: move |_| {
                                let _ = send_ui_event(&RenameProjectEvent {
                                    url: row.url.clone(),
                                    name: format!("{} ★", row.name),
                                });
                            },
                            "Star"
                        }
                    }
                }
            }
        }
    }
}

fn spawn_root(workspace: Res<DemoWorkspace>, mut commands: Commands) {
    commands.spawn(Root(workspace.root.clone()));
}

fn handle_register(
    trigger: On<UiEvent<RegisterProjectEvent>>,
    mut workspace: ResMut<DemoWorkspace>,
    mut commands: Commands,
) {
    let name = trigger.event().name.trim();
    if name.is_empty() {
        return;
    }
    workspace.next_index += 1;
    let url = format!("vmux://projects/demo-{}", workspace.next_index);
    commands.spawn(PendingProjectSave {
        root: workspace.root.clone(),
        expected: 0,
        project: Saved {
            root: workspace.root.clone(),
            id: Id(url),
            directory: workspace.repo_dir.clone(),
            name: name.to_string(),
            repository: Some("https://github.com/vmux-ai/vmux.git".into()),
            revision: 0,
        },
    });
}

// Performs an optimistic-concurrency rename using the project's current revision.
fn handle_rename(
    trigger: On<UiEvent<RenameProjectEvent>>,
    workspace: Res<DemoWorkspace>,
    projects: Query<(&Id, &Revision), With<Project>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let name = event.name.trim();
    if name.is_empty() {
        return;
    }
    let Some((_, revision)) = projects.iter().find(|(id, _)| id.0 == event.url) else {
        return;
    };
    commands.spawn(PendingProjectSave {
        root: workspace.root.clone(),
        expected: revision.0,
        project: Saved {
            root: workspace.root.clone(),
            id: Id(event.url.clone()),
            directory: workspace.repo_dir.clone(),
            name: name.to_string(),
            repository: Some("https://github.com/vmux-ai/vmux.git".into()),
            revision: revision.0,
        },
    });
}

fn record_write_status(
    mut completed: MessageReader<WriteCompleted>,
    mut workspace: ResMut<DemoWorkspace>,
) {
    for event in completed.read() {
        workspace.status = match &event.result {
            Ok(_) => String::from("Saved to .projects.ron"),
            Err(error) => format!("Save error: {error:?}"),
        };
    }
}

fn publish_projects(
    roots: Query<Has<Ready>, With<Root>>,
    projects: Query<(&Id, &Name, &Revision), With<Project>>,
    workspace: Res<DemoWorkspace>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ProjectsUiState>,
) {
    let ready = roots.iter().any(|is_ready| is_ready);
    let mut rows: Vec<ProjectRow> = projects
        .iter()
        .map(|(id, name, revision)| ProjectRow {
            url: id.0.clone(),
            name: name.as_str().to_string(),
            revision: revision.0,
        })
        .collect();
    rows.sort_by(|left, right| left.url.cmp(&right.url));
    writer.sync_all(
        pages,
        &ProjectsUiState {
            ready,
            status: workspace.status.clone(),
            projects: rows,
        },
    );
}

#[contract(Default, Eq)]
struct ProjectRow {
    url: String,
    name: String,
    revision: u64,
}

#[ui_state(Default, Eq)]
struct ProjectsUiState {
    ready: bool,
    status: String,
    projects: Vec<ProjectRow>,
}

#[ui_event(Eq)]
struct RegisterProjectEvent {
    name: String,
}

#[ui_event(Eq)]
struct RenameProjectEvent {
    url: String,
    name: String,
}

#[derive(Resource)]
struct DemoWorkspace {
    _temp: tempfile::TempDir,
    root: PathBuf,
    repo_dir: PathBuf,
    status: String,
    next_index: u64,
}
