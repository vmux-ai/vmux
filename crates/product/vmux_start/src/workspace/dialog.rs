use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::StartSelectWorkspace;
use vmux_contract::launcher::{HostsLauncher, WorkspaceSelectionError, WorkspaceSelectionState};
use vmux_ecs::{OperationBundle, OperationState, OperationTarget, PageMetadata, UiEvent};
use vmux_git::GitTask;
use vmux_git::worktree::{CheckoutInfo, InitCheckout};
use vmux_i18n::translate;
use vmux_window::dialog::{
    DialogButtons, FolderPickOutcome, FolderPickSpec, MessageDialogOutcome, MessageDialogSpec,
    NativeDialogPlugin, NativeDialogSet,
};

use super::WorkspacePhase;
use super::{Chosen, PickerRevision};

pub(super) struct WorkspaceDialogPlugin;

impl Plugin for WorkspaceDialogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(NativeDialogPlugin)
            .add_observer(select)
            .add_observer(folder_picked)
            .add_observer(initialize_git)
            .add_systems(
                Update,
                (
                    finish_pickers,
                    finish_initialize_prompts,
                    finish_initialize_git,
                )
                    .chain()
                    .after(NativeDialogSet::Collect)
                    .in_set(WorkspacePhase::Dialog),
            );
    }
}

#[derive(Component)]
pub(super) struct Picker {
    webview: Entity,
    revision: u64,
}

#[derive(Component)]
pub(super) struct InitializePrompt {
    webview: Entity,
    revision: u64,
    path: PathBuf,
}

#[derive(Component)]
pub(super) struct InitializeGitTask {
    pub(super) webview: Entity,
    revision: u64,
    path: PathBuf,
    task: GitTask<Result<(), String>>,
}

#[derive(EntityEvent)]
pub(super) struct FolderPicked {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) revision: u64,
    pub(super) path: PathBuf,
}

#[derive(EntityEvent)]
pub(super) struct InitializeGitRequested {
    #[event_target]
    pub(super) webview: Entity,
    pub(super) revision: u64,
    pub(super) path: PathBuf,
}

fn select(
    trigger: On<UiEvent<StartSelectWorkspace>>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    pending_pickers: Query<&Picker>,
    pending_prompts: Query<&InitializePrompt>,
    pending_inits: Query<&InitializeGitTask>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((page, current_revision)) = pages.get(webview) else {
        return;
    };
    if !page.url.starts_with(crate::StartPlugin::url())
        || pending_pickers
            .iter()
            .any(|picker| picker.webview == webview)
        || pending_prompts
            .iter()
            .any(|prompt| prompt.webview == webview)
        || pending_inits.iter().any(|task| task.webview == webview)
    {
        return;
    }
    let revision = current_revision.map_or(1, |revision| revision.0.wrapping_add(1).max(1));
    commands.entity(webview).insert(PickerRevision(revision));
    let initial_dir = PathBuf::from(InitialDirCandidates {
        projects_path: projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path())
            .ok()
            .map(Path::to_path_buf),
        current_dir: &trigger.event().payload.current_dir,
        home: Some(vmux_profile::Paths::current().home()),
    });
    commands.spawn((
        OperationBundle::named("start.workspace_picker"),
        OperationTarget::new(webview),
        Picker { webview, revision },
        FolderPickSpec {
            title: Some(translate("agent-project-choose")),
            directory: Some(initial_dir),
        },
    ));
}

fn finish_pickers(
    pending: Query<(Entity, &Picker, Option<&FolderPickOutcome>, &OperationState)>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for (entity, picker, result, state) in &pending {
        if let Some(result) = result {
            commands.entity(entity).despawn();
            let Some(path) = result.0.clone() else {
                continue;
            };
            let valid = pages.get(picker.webview).is_ok_and(|(page, current)| {
                page.url.starts_with(crate::StartPlugin::url())
                    && current.is_some_and(|current| current.0 == picker.revision)
            });
            if !valid {
                continue;
            }
            commands.trigger(FolderPicked {
                webview: picker.webview,
                revision: picker.revision,
                path,
            });
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn folder_picked(
    trigger: On<FolderPicked>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let valid = pages.get(event.webview).is_ok_and(|(page, current)| {
        page.url.starts_with(crate::StartPlugin::url())
            && current.is_some_and(|current| current.0 == event.revision)
    });
    if !valid {
        return;
    }
    let Ok(path) = event.path.canonicalize() else {
        commands.entity(event.webview).insert((
            WorkspaceSelectionError(translate("project-directory-unavailable")),
            WorkspaceSelectionState::Failed,
        ));
        return;
    };
    if !path.is_dir() {
        commands.entity(event.webview).insert((
            WorkspaceSelectionError(translate("project-directory-unavailable")),
            WorkspaceSelectionState::Failed,
        ));
        return;
    }
    if path
        .ancestors()
        .any(|ancestor| ancestor.join(".git").exists())
    {
        commands.trigger(Chosen {
            webview: event.webview,
            path,
        });
        return;
    }
    commands.spawn((
        OperationBundle::named("start.initialize_git_prompt"),
        OperationTarget::new(event.webview),
        InitializePrompt {
            webview: event.webview,
            revision: event.revision,
            path,
        },
        MessageDialogSpec {
            title: translate("space-initialize-git-question"),
            description: translate("project-import-not-repository"),
            buttons: DialogButtons::YesNo,
            ..Default::default()
        },
    ));
}

fn finish_initialize_prompts(
    pending: Query<(
        Entity,
        &InitializePrompt,
        Option<&MessageDialogOutcome>,
        &OperationState,
    )>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for (entity, prompt, result, state) in &pending {
        if let Some(result) = result {
            commands.entity(entity).despawn();
            let valid = pages.get(prompt.webview).is_ok_and(|(page, current)| {
                page.url.starts_with(crate::StartPlugin::url())
                    && current.is_some_and(|current| current.0 == prompt.revision)
            });
            if !valid {
                continue;
            }
            if result.0 {
                commands.trigger(InitializeGitRequested {
                    webview: prompt.webview,
                    revision: prompt.revision,
                    path: prompt.path.clone(),
                });
            } else {
                commands.trigger(Chosen {
                    webview: prompt.webview,
                    path: prompt.path.clone(),
                });
            }
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn initialize_git(
    trigger: On<InitializeGitRequested>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    runtime: Res<vmux_git::Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let valid = pages.get(event.webview).is_ok_and(|(page, current)| {
        page.url.starts_with(crate::StartPlugin::url())
            && current.is_some_and(|current| current.0 == event.revision)
    });
    if !valid {
        return;
    }
    let path = event.path.clone();
    let init_path = path.clone();
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let Some(task) = GitTask::try_from((&runtime.operations, wake, move || {
        CheckoutInfo::try_from(InitCheckout(&init_path))
            .map(|_| ())
            .map_err(|error| error.0)
    }))
    .ok() else {
        commands.entity(event.webview).insert((
            WorkspaceSelectionError("git operation queue is full".to_string()),
            WorkspaceSelectionState::Failed,
        ));
        return;
    };
    commands
        .entity(event.webview)
        .remove::<WorkspaceSelectionError>()
        .insert(WorkspaceSelectionState::Pending);
    commands.spawn(InitializeGitTask {
        webview: event.webview,
        revision: event.revision,
        path,
        task,
    });
}

fn finish_initialize_git(
    mut pending: Query<(Entity, &mut InitializeGitTask)>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for (entity, mut init) in &mut pending {
        let Some(result) = init.task.next() else {
            continue;
        };
        commands.entity(entity).despawn();
        let valid = pages.get(init.webview).is_ok_and(|(page, current)| {
            page.url.starts_with(crate::StartPlugin::url())
                && current.is_some_and(|current| current.0 == init.revision)
        });
        if !valid {
            continue;
        }
        match result {
            Ok(Ok(())) => commands.trigger(Chosen {
                webview: init.webview,
                path: init.path.clone(),
            }),
            Ok(Err(error)) => {
                commands.entity(init.webview).insert((
                    WorkspaceSelectionError(error),
                    WorkspaceSelectionState::Failed,
                ));
            }
            Err(_) => {
                commands.entity(init.webview).insert((
                    WorkspaceSelectionError("git initialization worker failed".to_string()),
                    WorkspaceSelectionState::Failed,
                ));
            }
        }
    }
}

struct InitialDirCandidates<'a> {
    projects_path: Option<PathBuf>,
    current_dir: &'a str,
    home: Option<PathBuf>,
}

impl From<InitialDirCandidates<'_>> for PathBuf {
    fn from(candidates: InitialDirCandidates<'_>) -> Self {
        candidates
            .projects_path
            .filter(|path| path.is_dir())
            .or_else(|| {
                PathBuf::from(candidates.current_dir)
                    .canonicalize()
                    .ok()
                    .filter(|path| path.is_dir())
            })
            .or_else(|| candidates.home.filter(|path| path.is_dir()))
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_test::TempDir;

    #[test]
    fn resolve_initial_dir_falls_through_non_directory_candidates() {
        let dir = TempDir::new("vmux-start-dialog").unwrap();
        let file = dir.write_file("not-a-dir", "x").unwrap();
        let current = dir.create_dir("current").unwrap();
        let home = dir.create_dir("home").unwrap();

        assert_eq!(
            PathBuf::from(InitialDirCandidates {
                projects_path: Some(file.clone()),
                current_dir: current.to_str().unwrap(),
                home: Some(home.clone()),
            }),
            current.canonicalize().unwrap()
        );
        assert_eq!(
            PathBuf::from(InitialDirCandidates {
                projects_path: Some(file.clone()),
                current_dir: file.to_str().unwrap(),
                home: Some(home.clone()),
            }),
            home
        );
        assert_eq!(
            PathBuf::from(InitialDirCandidates {
                projects_path: Some(file.clone()),
                current_dir: file.to_str().unwrap(),
                home: Some(file.clone()),
            }),
            PathBuf::from("/")
        );
    }
}
