use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::space::{ProjectRemoveRequest, ProjectRenameRequest};
use vmux_contract::event::space::{ProjectActivateRequest, ProjectPickerRequest};
use vmux_contract::layout::window::WindowScope;
use vmux_ecs::{OperationBundle, OperationState, OperationTarget};
use vmux_manifest::settings::SettingsSaveRequest;
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::{
    PendingProjectRemoval, PendingProjectSave, ProjectChanged, ProjectId, ProjectSaved,
    RecordLookup, RegistrationData, RegistrationFilter, RootReady, StoreSet, UrlLookup,
};

use crate::settings::SpaceConfig;
use vmux_ui::i18n::translate;
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec, NativeDialogPlugin, NativeDialogSet};

pub(super) struct ProjectCatalogPlugin;

impl Plugin for ProjectCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProjectChanged>()
            .add_plugins((
                NativeDialogPlugin,
                UiIpcEventPlugin::<(ProjectRenameRequest, ProjectRemoveRequest)>::default(),
            ))
            .add_observer(rename)
            .add_observer(remove)
            .add_observer(pick)
            .add_systems(
                Update,
                (
                    associate.after(StoreSet::Load).before(StoreSet::Write),
                    finish_picks.after(NativeDialogSet::Collect),
                ),
            );
    }
}

fn rename(
    trigger: On<vmux_ecs::UiEvent<ProjectRenameRequest>>,
    scope: WindowScope,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    if scope.current_space(trigger.event().page).is_none() {
        return;
    }
    let request = &trigger.event().payload;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(record) = RecordLookup::from((&registrations, root, request.id.as_str())).0 else {
        return;
    };
    commands.spawn((
        OperationBundle::named("project.save").running(),
        PendingProjectSave {
            root: root.to_path_buf(),
            expected: record.revision,
            project: ProjectSaved {
                root: root.to_path_buf(),
                id: ProjectId(request.id.clone()),
                directory: record.directory,
                name: request.name.clone(),
                repository: record.repository,
                revision: 0,
            },
        },
    ));
}

fn remove(
    trigger: On<vmux_ecs::UiEvent<ProjectRemoveRequest>>,
    scope: WindowScope,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    if scope.current_space(trigger.event().page).is_none() {
        return;
    }
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let id = &trigger.event().payload.id;
    if RecordLookup::from((&registrations, root, id.as_str()))
        .0
        .is_none()
    {
        return;
    }
    commands.spawn((
        OperationBundle::named("project.delete").running(),
        PendingProjectRemoval {
            root: root.to_path_buf(),
            url: id.clone(),
        },
    ));
}

fn associate(
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut changed: MessageReader<ProjectChanged>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let updated = changed.read().count() > 0;
    let Some(mut config) = config.iter_mut().next() else {
        return;
    };
    let is_changed = config.is_changed();
    if !updated && !is_changed {
        return;
    }
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if RootReady::try_from((&registrations, root)) != Ok(RootReady(true)) {
        return;
    }
    let root = root.to_path_buf();
    let mut candidates = BTreeMap::new();
    for project in config
        .projects
        .iter()
        .chain(config.spaces.values().flat_map(|space| &space.projects))
    {
        candidates
            .entry(project.path.clone())
            .or_insert_with(|| project.clone());
    }
    let mut associated = false;
    let inner = config.bypass_change_detection();
    for project in candidates.into_values() {
        let directory = Path::new(&project.path);
        let Some(id) = UrlLookup::from((&registrations, root.as_path(), directory)).0 else {
            continue;
        };
        for entry in inner
            .projects
            .iter_mut()
            .chain(inner.spaces.values_mut().flat_map(|s| &mut s.projects))
        {
            if entry.path == project.path && entry.id != id {
                entry.id = id.clone();
                associated = true;
            }
        }
    }
    if associated {
        config.set_changed();
        saves.write(SettingsSaveRequest);
    }
}

#[derive(Component)]
pub(super) struct PendingProjectPicker {
    webview: Entity,
    pane_id: Option<u64>,
}

pub(super) struct PickerDirectory<'a>(pub(super) &'a Path, pub(super) &'a str);

impl From<PickerDirectory<'_>> for PathBuf {
    fn from(PickerDirectory(base, path): PickerDirectory<'_>) -> Self {
        let mut current = if path.trim().is_empty() {
            base.to_path_buf()
        } else {
            PathBuf::from(path.trim())
        };
        while !current.is_dir() && current.pop() {}
        if current.is_dir() {
            return current;
        }
        vmux_path::UserHome::current()
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

fn pick(
    trigger: On<vmux_ecs::UiEvent<ProjectPickerRequest>>,
    pending: Query<&PendingProjectPicker>,
    catalog: Query<ProjectsRootQuery, ProjectsRootFilter>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if pending.iter().any(|picker| picker.webview == event.page) {
        return;
    }
    let projects = catalog
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
        .map(PathBuf::from)
        .unwrap_or_default();
    let initial = PathBuf::from(PickerDirectory(&projects, &event.payload.current_dir));
    commands.spawn((
        OperationBundle::named("space.project_picker"),
        OperationTarget::new(event.page),
        PendingProjectPicker {
            webview: event.page,
            pane_id: event.payload.pane_id,
        },
        FolderPickSpec {
            title: Some(translate("agent-project-choose")),
            directory: Some(initial),
        },
    ));
}

fn finish_picks(
    pending: Query<(
        Entity,
        &PendingProjectPicker,
        Option<&FolderPickOutcome>,
        &OperationState,
    )>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut config: Query<&mut SpaceConfig>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut commands: Commands,
) {
    let mut config = config.iter_mut().next();
    for (entity, picker, result, state) in &pending {
        let Some(result) = result else {
            if !matches!(state, OperationState::Pending | OperationState::Running) {
                commands.entity(entity).despawn();
            }
            continue;
        };
        let selected = result
            .0
            .as_ref()
            .and_then(|path| path.canonicalize().ok())
            .filter(|path| path.is_dir());
        if let Some(path) = selected {
            if let Ok(root) = projects
                .single()
                .map_err(vmux_profile::ProjectsRootError::from)
                .and_then(|item| item.path())
                && RootReady::try_from((&registrations, root)) == Ok(RootReady(true))
            {
                let id = UrlLookup::from((&registrations, root, path.as_path())).0;
                let id = if let Some(id) = id {
                    id
                } else {
                    let id = format!("{}{}", super::PROJECTS_ROOT, uuid::Uuid::new_v4());
                    let path_text = path.to_string_lossy();
                    let name = config
                        .as_deref()
                        .and_then(|config| {
                            config
                                .projects
                                .iter()
                                .chain(config.spaces.values().flat_map(|s| &s.projects))
                                .find(|p| {
                                    p.path == path_text.as_ref()
                                        || p.as_ref() == path_text.as_ref()
                                        || p.id == path_text.as_ref()
                                })
                        })
                        .map(|project| <&str>::from(project).to_string())
                        .unwrap_or_else(|| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        });
                    commands.spawn((
                        OperationBundle::named("project.save").running(),
                        PendingProjectSave {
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
                if let Some(config) = config.as_mut() {
                    let path_str = path.to_string_lossy();
                    let inner = config.bypass_change_detection();
                    let mut changed = false;
                    for entry in inner
                        .projects
                        .iter_mut()
                        .chain(inner.spaces.values_mut().flat_map(|s| &mut s.projects))
                    {
                        if entry.path == path_str.as_ref() && entry.id != id {
                            entry.id = id.clone();
                            changed = true;
                        }
                    }
                    if changed {
                        config.set_changed();
                        saves.write(SettingsSaveRequest);
                    }
                }
            }
            commands.trigger(vmux_ecs::UiEvent {
                page: picker.webview,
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
