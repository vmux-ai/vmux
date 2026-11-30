use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_api::space::{ProjectRemoveRequest, ProjectRenameRequest};
use vmux_ecs::Operation;
use vmux_ecs::event::space::{ProjectActivateRequest, ProjectPickerRequest};
use vmux_ecs::profile::Projects;
use vmux_layout::window::WindowScope;
use vmux_project::{
    ProjectChanged, ProjectId, ProjectRoute, ProjectSaved, Registrations, RemoveProjectRequest,
    SaveProjectRequest, StoreSet,
};
use vmux_setting::{AppSettings, SettingsSaveRequest};
use vmux_ui::i18n::translate;

pub(super) struct ProjectCatalogPlugin;

impl Plugin for ProjectCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(ProjectRenameRequest, ProjectRemoveRequest)>::default())
            .add_observer(rename)
            .add_observer(remove)
            .add_observer(pick)
            .add_systems(
                Update,
                (
                    associate.after(StoreSet::Load).before(StoreSet::Write),
                    finish_picks,
                ),
            );
    }
}

fn rename(
    trigger: On<UiInput<ProjectRenameRequest>>,
    scope: WindowScope,
    projects: Projects,
    registrations: Registrations,
    mut commands: Commands,
) {
    if scope.current_space(trigger.event().webview).is_none() {
        return;
    }
    let request = &trigger.event().payload;
    let Ok(root) = projects.path() else {
        return;
    };
    let Some((_, cwd, repository, revision)) = registrations.get(root, &request.id) else {
        return;
    };
    commands.spawn((
        Operation::bundle("project.save").unwrap().running(),
        SaveProjectRequest {
            root: root.to_path_buf(),
            expected: revision.0,
            project: ProjectSaved {
                root: root.to_path_buf(),
                id: ProjectId(request.id.clone()),
                directory: cwd.0.clone(),
                name: request.name.clone(),
                repository: repository.0.clone(),
                revision: 0,
            },
        },
    ));
}

fn remove(
    trigger: On<UiInput<ProjectRemoveRequest>>,
    scope: WindowScope,
    projects: Projects,
    registrations: Registrations,
    mut commands: Commands,
) {
    if scope.current_space(trigger.event().webview).is_none() {
        return;
    }
    let Ok(root) = projects.path() else {
        return;
    };
    let id = &trigger.event().payload.id;
    if registrations.get(root, id).is_none() {
        return;
    }
    commands.spawn((
        Operation::bundle("project.delete").unwrap().running(),
        RemoveProjectRequest {
            root: root.to_path_buf(),
            url: id.clone(),
        },
    ));
}

fn associate(
    projects: Projects,
    registrations: Registrations,
    mut changed: MessageReader<ProjectChanged>,
    settings: Option<ResMut<AppSettings>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let updated = changed.read().count() > 0;
    let Some(mut settings) = settings else {
        return;
    };
    if !updated && !settings.is_changed() {
        return;
    }
    let Ok(root) = projects.path() else {
        return;
    };
    if registrations.ready(root) != Ok(true) {
        return;
    }
    let root = root.to_path_buf();
    let mut candidates = BTreeMap::new();
    for project in settings
        .projects
        .iter()
        .chain(settings.spaces.values().flat_map(|space| &space.projects))
    {
        candidates
            .entry(project.path.clone())
            .or_insert_with(|| project.clone());
    }
    let mut associated = false;
    for project in candidates.into_values() {
        let directory = Path::new(&project.path);
        let Some(id) = registrations.url_for_directory(&root, directory) else {
            continue;
        };
        associated |= settings
            .bypass_change_detection()
            .associate_project(&project.path, &id);
    }
    if associated {
        settings.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

#[derive(Component)]
pub(super) struct PendingProjectPicker {
    webview: Entity,
    pane_id: Option<u64>,
    task: Task<Option<PathBuf>>,
}

impl PendingProjectPicker {
    pub(super) fn initial_directory(path: &str, projects: &Path) -> PathBuf {
        let mut current = if path.trim().is_empty() {
            projects.to_path_buf()
        } else {
            PathBuf::from(path.trim())
        };
        while !current.is_dir() && current.pop() {}
        if current.is_dir() {
            return current;
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

fn pick(
    trigger: On<UiInput<ProjectPickerRequest>>,
    pending: Query<&PendingProjectPicker>,
    catalog: Projects,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if pending.iter().any(|picker| picker.webview == event.webview) {
        return;
    }
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let current_dir = event.payload.current_dir.clone();
    let projects = catalog.path().map(PathBuf::from).unwrap_or_default();
    let task = IoTaskPool::get().spawn(async move {
        let initial = PendingProjectPicker::initial_directory(&current_dir, &projects);
        let selected = rfd::AsyncFileDialog::new()
            .set_title(translate("agent-project-choose"))
            .set_directory(initial)
            .pick_folder()
            .await
            .map(|folder| folder.path().to_path_buf())
            .and_then(|path| path.canonicalize().ok())
            .filter(|path| path.is_dir());
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        selected
    });
    commands.spawn(PendingProjectPicker {
        webview: event.webview,
        pane_id: event.payload.pane_id,
        task,
    });
}

fn finish_picks(
    mut pending: Query<(Entity, &mut PendingProjectPicker)>,
    projects: Projects,
    registrations: Registrations,
    settings: Option<ResMut<AppSettings>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    let mut settings = settings;
    for (entity, mut picker) in &mut pending {
        let Some(selected) = future::block_on(future::poll_once(&mut picker.task)) else {
            continue;
        };
        if let Some(path) = selected {
            if let Ok(root) = projects.path()
                && registrations.ready(root) == Ok(true)
            {
                let id = registrations.url_for_directory(root, &path);
                let id = if let Some(id) = id {
                    id
                } else {
                    let id = format!("{}{}", ProjectRoute::ROOT, uuid::Uuid::new_v4());
                    let name = settings
                        .as_deref()
                        .and_then(|settings| settings.project(&path.to_string_lossy()))
                        .map(|project| project.display_label().to_string())
                        .unwrap_or_else(|| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        });
                    commands.spawn((
                        Operation::bundle("project.save").unwrap().running(),
                        SaveProjectRequest {
                            root: root.to_path_buf(),
                            expected: 0,
                            project: ProjectSaved {
                                root: root.to_path_buf(),
                                id: ProjectId(id.clone()),
                                directory: path.clone(),
                                name,
                                repository: None,
                                revision: 0,
                            },
                        },
                    ));
                    id
                };
                if let Some(settings) = settings.as_mut()
                    && settings.associate_project(&path.to_string_lossy(), &id)
                {
                    saves.write(SettingsSaveRequest);
                }
            }
            commands.trigger(UiInput {
                webview: picker.webview,
                payload: ProjectActivateRequest {
                    path: path.to_string_lossy().into_owned(),
                    branch: String::new(),
                    checkout: String::new(),
                    pane_id: picker.pane_id,
                },
            });
        }
        commands.entity(entity).despawn();
    }
}
