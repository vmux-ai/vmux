use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use checkout::WorkspaceCheckoutPlugin;
use dialog::WorkspaceDialogPlugin;
use vmux_api::command_bar::{
    CommandBarUiState, CommandBarWorkspaceSelection, StartGoToBranch, StartSelectWorkspace,
};
use vmux_contract::launcher::{HostsLauncher, WorkspaceSelectionError, WorkspaceSelectionState};
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_ecs::{Cwd, PageMetadata, UiIpcEventPlugin, UiStateWrite};
use vmux_feature::command::CommandBarWorkDirectory;
#[cfg(test)]
use vmux_git::worktree::CheckoutPlugin;
use vmux_git::worktree::{CancelCheckout, CheckoutWorkDirectory, ManagedWorktreeRoot};

mod checkout;
mod dialog;
#[cfg(test)]
mod tests;

pub(crate) struct WorkspacePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WorkspacePhase {
    Checkout,
    Dialog,
}

impl bevy_app::Plugin for WorkspacePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<vmux_git::GitRuntime>()
            .add_plugins((
                UiIpcEventPlugin::<(StartSelectWorkspace, StartGoToBranch)>::default(),
                WorkspaceCheckoutPlugin,
                WorkspaceDialogPlugin,
            ))
            .add_observer(project_selection)
            .add_observer(clear_selection)
            .configure_sets(
                Update,
                (WorkspacePhase::Checkout, WorkspacePhase::Dialog)
                    .chain()
                    .before(Binding),
            )
            .add_systems(Update, (pin, release).in_set(Binding));
        if app
            .world_mut()
            .query_filtered::<Entity, With<ManagedWorktreeRoot>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Managed worktree root"),
                ManagedWorktreeRoot::default(),
            ));
        }
    }
}

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Binding;

#[derive(Component)]
struct Pinned;

#[derive(Component, Default)]
struct PickerRevision(u64);

#[derive(Component)]
struct Selection {
    operation: Entity,
}

#[derive(Component)]
struct Applied;

#[derive(Component)]
struct LauncherCheckout;

#[derive(EntityEvent)]
struct Chosen {
    #[event_target]
    webview: Entity,
    path: PathBuf,
}

fn project_selection(
    event: On<Insert<WorkspaceSelectionState>>,
    states: Query<(&WorkspaceSelectionState, Option<&WorkspaceSelectionError>)>,
    mut commands: Commands,
) {
    let Ok((state, error)) = states.get(event.entity) else {
        return;
    };
    let projection = match state {
        WorkspaceSelectionState::Ready => CommandBarWorkspaceSelection::default(),
        WorkspaceSelectionState::Pending => CommandBarWorkspaceSelection {
            pending: true,
            error: String::new(),
        },
        WorkspaceSelectionState::Failed => CommandBarWorkspaceSelection {
            pending: false,
            error: error.map(|error| error.0.clone()).unwrap_or_default(),
        },
    };
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        event.entity,
        &projection,
    ));
}

fn clear_selection(event: On<Remove<WorkspaceSelectionState>>, mut commands: Commands) {
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        event.entity,
        &CommandBarWorkspaceSelection::default(),
    ));
}

fn pin(
    pages: Query<(Entity, &PageMetadata), (With<HostsLauncher>, Without<Pinned>)>,
    parents: Query<&ChildOf>,
    directories: Query<&Cwd>,
    work_directories: Query<&CommandBarWorkDirectory>,
    tabs: Query<(&Tab, Option<&TabWorkspace>)>,
    layout: vmux_contract::layout::stack::LayoutFocus,
    mut commands: Commands,
) {
    for (webview, metadata) in &pages {
        if !metadata.url.starts_with(crate::StartPlugin::url()) {
            continue;
        }
        if layout.tab_of(webview).is_none() {
            continue;
        }
        let Ok(parent) = parents.get(webview) else {
            continue;
        };
        let mut current = parent.parent();
        let mut dir = PathBuf::new();
        for _ in 0..32 {
            if let Ok(cwd) = directories.get(current) {
                dir = cwd.0.clone();
                break;
            }
            if let Ok(cwd) = work_directories.get(current) {
                dir = PathBuf::from(&cwd.0);
                break;
            }
            if let Ok((tab, workspace)) = tabs.get(current) {
                dir = tab
                    .startup_dir
                    .as_deref()
                    .or_else(|| workspace.map(|workspace| workspace.project_dir.as_str()))
                    .map(PathBuf::from)
                    .unwrap_or_default();
                break;
            }
            let Ok(parent) = parents.get(current) else {
                break;
            };
            current = parent.parent();
        }
        let directory = dir.to_string_lossy().into_owned();
        commands.entity(webview).insert((
            Pinned,
            CommandBarWorkDirectory(directory.clone()),
            CheckoutWorkDirectory(directory),
        ));
    }
}

fn release(
    pages: Populated<(Entity, &PageMetadata, Option<&Selection>), With<Pinned>>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (webview, metadata, selection) in &pages {
        if !metadata.url.starts_with(crate::StartPlugin::url()) {
            if let Some(selection) = selection {
                cancels.write(CancelCheckout {
                    operation: selection.operation,
                });
            }
            commands.entity(webview).remove::<(
                Pinned,
                PickerRevision,
                CommandBarWorkDirectory,
                CheckoutWorkDirectory,
                Selection,
                WorkspaceSelectionState,
                WorkspaceSelectionError,
                Applied,
            )>();
        }
    }
}
