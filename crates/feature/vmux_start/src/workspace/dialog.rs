use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::UiInput;
use vmux_api::command_bar::StartSelectWorkspace;
use vmux_ecs::PageMetadata;
use vmux_ecs::launcher::{HostsLauncher, WorkspaceSelectionError, WorkspaceSelectionState};
use vmux_ui::i18n::translate;

use super::WorkspacePhase;
use super::{Chosen, PickerRevision};

pub(super) struct WorkspaceDialogPlugin;

impl Plugin for WorkspaceDialogPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(select)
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
                    .in_set(WorkspacePhase::Dialog),
            );
    }
}

#[derive(Component)]
pub(super) struct Picker {
    webview: Entity,
    revision: u64,
    task: Task<Option<PathBuf>>,
}

#[derive(Component)]
pub(super) struct InitializePrompt {
    webview: Entity,
    revision: u64,
    path: PathBuf,
    task: Task<bool>,
}

#[derive(Component)]
pub(super) struct InitializeGitTask {
    pub(super) webview: Entity,
    revision: u64,
    path: PathBuf,
    task: vmux_git::GitTask<Result<(), String>>,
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
    trigger: On<UiInput<StartSelectWorkspace>>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    pending_pickers: Query<&Picker>,
    pending_prompts: Query<&InitializePrompt>,
    pending_inits: Query<&InitializeGitTask>,
    projects: vmux_ecs::profile::Projects,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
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
    let revision = PickerRevision::next(current_revision);
    commands.entity(webview).insert(PickerRevision(revision));
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let initial_dir = projects
        .path()
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            PathBuf::from(&trigger.event().payload.current_dir)
                .canonicalize()
                .ok()
        })
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from("/"));
    let task = IoTaskPool::get().spawn(async move {
        let selected = rfd::AsyncFileDialog::new()
            .set_title(translate("agent-project-choose"))
            .set_directory(initial_dir)
            .pick_folder()
            .await
            .map(|handle| handle.path().to_path_buf());
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        selected
    });
    commands.spawn(Picker {
        webview,
        revision,
        task,
    });
}

fn finish_pickers(
    mut pending: Query<(Entity, &mut Picker)>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for (entity, mut picker) in &mut pending {
        let Some(selected) = future::block_on(future::poll_once(&mut picker.task)) else {
            continue;
        };
        commands.entity(entity).despawn();
        let Some(path) = selected else {
            continue;
        };
        let valid = pages.get(picker.webview).is_ok_and(|(page, current)| {
            page.url.starts_with(crate::StartPlugin::url())
                && current.is_some_and(|current| current.matches(picker.revision))
        });
        if !valid {
            continue;
        }
        commands.trigger(FolderPicked {
            webview: picker.webview,
            revision: picker.revision,
            path,
        });
    }
}

fn folder_picked(
    trigger: On<FolderPicked>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let valid = pages.get(event.webview).is_ok_and(|(page, current)| {
        page.url.starts_with(crate::StartPlugin::url())
            && current.is_some_and(|current| current.matches(event.revision))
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
    if path.join(".git").exists() {
        commands.trigger(Chosen {
            webview: event.webview,
            path,
        });
        return;
    }
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let task = IoTaskPool::get().spawn(async move {
        let confirmed = matches!(
            rfd::AsyncMessageDialog::new()
                .set_title(translate("space-initialize-git-question"))
                .set_description(translate("project-import-not-repository"))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                .await,
            rfd::MessageDialogResult::Yes
        );
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        confirmed
    });
    commands.spawn(InitializePrompt {
        webview: event.webview,
        revision: event.revision,
        path,
        task,
    });
}

fn finish_initialize_prompts(
    mut pending: Query<(Entity, &mut InitializePrompt)>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    mut commands: Commands,
) {
    for (entity, mut prompt) in &mut pending {
        let Some(confirmed) = future::block_on(future::poll_once(&mut prompt.task)) else {
            continue;
        };
        commands.entity(entity).despawn();
        let valid = pages.get(prompt.webview).is_ok_and(|(page, current)| {
            page.url.starts_with(crate::StartPlugin::url())
                && current.is_some_and(|current| current.matches(prompt.revision))
        });
        if !valid {
            continue;
        }
        if confirmed {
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
    }
}

fn initialize_git(
    trigger: On<InitializeGitRequested>,
    pages: Query<(&PageMetadata, Option<&PickerRevision>), With<HostsLauncher>>,
    runtime: Res<vmux_git::GitRuntime>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let valid = pages.get(event.webview).is_ok_and(|(page, current)| {
        page.url.starts_with(crate::StartPlugin::url())
            && current.is_some_and(|current| current.matches(event.revision))
    });
    if !valid {
        return;
    }
    let path = event.path.clone();
    let init_path = path.clone();
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let Some(task) = runtime.spawn_operation(wake, move || {
        vmux_git::worktree::CheckoutInfo::initialize(&init_path)
            .map(|_| ())
            .map_err(|error| error.0)
    }) else {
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
        let Some(result) = init.task.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        let valid = pages.get(init.webview).is_ok_and(|(page, current)| {
            page.url.starts_with(crate::StartPlugin::url())
                && current.is_some_and(|current| current.matches(init.revision))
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
