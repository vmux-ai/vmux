use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiStateWrite};
use vmux_feature::command::{CommandBindingPlugin, CommandDispatch};

use crate::event::{GitFetchRequest, GitPullRequest, GitPushRequest, GitRepositoryRequest};
use crate::state::{GitPageControllerState, GitPanel, GitSelectionReveal, GitUiState};

use super::super::state::GitState;
use super::SelectionRevealRevision;
use super::keyboard::{DispatchBranchKey, DispatchFileKey, DispatchHistoryKey, SelectionDirection};

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                GitSelectNextBinding::COMMAND_BINDING,
                GitSelectPreviousBinding::COMMAND_BINDING,
                GitNextPanelBinding::COMMAND_BINDING,
                GitPreviousPanelBinding::COMMAND_BINDING,
                GitPanelBinding::COMMAND_BINDING,
                GitToggleShortcutHelpBinding::COMMAND_BINDING,
                GitDismissBinding::COMMAND_BINDING,
                GitFetchBinding::COMMAND_BINDING,
                GitPullBinding::COMMAND_BINDING,
                GitPushBinding::COMMAND_BINDING,
                GitRefreshBinding::COMMAND_BINDING,
                GitFileKeyBinding::COMMAND_BINDING,
                GitBranchKeyBinding::COMMAND_BINDING,
                GitHistoryKeyBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(select_next)
        .add_observer(select_previous)
        .add_observer(next_panel)
        .add_observer(previous_panel)
        .add_observer(select_panel)
        .add_observer(toggle_shortcut_help)
        .add_observer(dismiss)
        .add_observer(fetch_repo)
        .add_observer(pull_repo)
        .add_observer(push_repo)
        .add_observer(refresh_repo)
        .add_observer(dispatch_file)
        .add_observer(dispatch_branch)
        .add_observer(dispatch_history);
    }
}

#[vmux_feature::command::command]
struct GitSelectNextBinding;

#[vmux_feature::command::command]
struct GitSelectPreviousBinding;

#[vmux_feature::command::command]
struct GitNextPanelBinding;

#[vmux_feature::command::command]
struct GitPreviousPanelBinding;

#[vmux_feature::command::command(binding)]
#[derive(Component)]
struct GitPanelBinding(GitPanel);

impl TryFrom<&str> for GitPanelBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "git_panel_files" => Ok(Self(GitPanel::Files)),
            "git_panel_branches" => Ok(Self(GitPanel::Branches)),
            "git_panel_commits" => Ok(Self(GitPanel::Commits)),
            "git_panel_stash" => Ok(Self(GitPanel::Stash)),
            _ => Err(()),
        }
    }
}

#[vmux_feature::command::command]
struct GitToggleShortcutHelpBinding;

#[vmux_feature::command::command]
struct GitDismissBinding;

#[vmux_feature::command::command]
struct GitFetchBinding;

#[vmux_feature::command::command]
struct GitPullBinding;

#[vmux_feature::command::command]
struct GitPushBinding;

#[vmux_feature::command::command]
struct GitRefreshBinding;

#[vmux_feature::command::command(binding)]
#[derive(Component)]
struct GitFileKeyBinding(&'static str);

impl TryFrom<&str> for GitFileKeyBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "git_toggle_stage" => Ok(Self("Space")),
            "git_stage_all" => Ok(Self("a")),
            "git_stash_push" => Ok(Self("s")),
            "git_amend" => Ok(Self("A")),
            "git_discard" => Ok(Self("x")),
            _ => Err(()),
        }
    }
}

#[vmux_feature::command::command(binding)]
#[derive(Component)]
struct GitBranchKeyBinding(&'static str);

impl TryFrom<&str> for GitBranchKeyBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "git_checkout_branch" => Ok(Self("c")),
            "git_rebase_branch" => Ok(Self("r")),
            "git_merge_branch" => Ok(Self("M")),
            "git_fast_forward_branch" => Ok(Self("f")),
            "git_create_branch" => Ok(Self("n")),
            "git_delete_branch" => Ok(Self("d")),
            _ => Err(()),
        }
    }
}

#[vmux_feature::command::command(binding)]
#[derive(Component)]
struct GitHistoryKeyBinding(&'static str);

impl TryFrom<&str> for GitHistoryKeyBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "git_checkout_commit" => Ok(Self("Space")),
            "git_cherry_pick_commit" => Ok(Self("C")),
            "git_revert_commit" => Ok(Self("t")),
            "git_stash_pop" => Ok(Self("g")),
            "git_stash_drop" => Ok(Self("d")),
            _ => Err(()),
        }
    }
}

fn select_next(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitSelectNextBinding>>,
    mut pages: Query<(
        &GitState,
        &mut GitPageControllerState,
        &mut SelectionRevealRevision,
    )>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok((state, mut controller, mut revision)) = pages.get_mut(page) else {
        return;
    };
    if let Ok(effect) = GitSelectionReveal::try_from((
        &mut *controller,
        SelectionDirection::Next,
        state,
        &mut *revision,
    )) {
        commands.trigger(UiStateWrite::<GitUiState>::from_event(page, &effect));
    }
}

fn select_previous(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitSelectPreviousBinding>>,
    mut pages: Query<(
        &GitState,
        &mut GitPageControllerState,
        &mut SelectionRevealRevision,
    )>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok((state, mut controller, mut revision)) = pages.get_mut(page) else {
        return;
    };
    if let Ok(effect) = GitSelectionReveal::try_from((
        &mut *controller,
        SelectionDirection::Previous,
        state,
        &mut *revision,
    )) {
        commands.trigger(UiStateWrite::<GitUiState>::from_event(page, &effect));
    }
}

fn next_panel(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitNextPanelBinding>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let Ok(mut controller) = pages.get_mut(trigger.event().invocation.caller) else {
        return;
    };
    let next = controller.focused_panel.next(false);
    controller.focused_panel = next;
    if next != GitPanel::Commits {
        controller.selected_commit.clear();
    }
}

fn previous_panel(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitPreviousPanelBinding>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let Ok(mut controller) = pages.get_mut(trigger.event().invocation.caller) else {
        return;
    };
    let next = controller.focused_panel.next(true);
    controller.focused_panel = next;
    if next != GitPanel::Commits {
        controller.selected_commit.clear();
    }
}

fn select_panel(
    trigger: On<CommandDispatch>,
    bindings: Query<&GitPanelBinding>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    let Ok(mut controller) = pages.get_mut(trigger.event().invocation.caller) else {
        return;
    };
    controller.focused_panel = binding.0;
    if binding.0 != GitPanel::Commits {
        controller.selected_commit.clear();
    }
}

fn toggle_shortcut_help(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitToggleShortcutHelpBinding>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let Ok(mut controller) = pages.get_mut(trigger.event().invocation.caller) else {
        return;
    };
    controller.shortcut_help_visible = !controller.shortcut_help_visible;
}

fn dismiss(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitDismissBinding>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let Ok(mut controller) = pages.get_mut(trigger.event().invocation.caller) else {
        return;
    };
    controller.confirm_discard.clear();
    controller.shortcut_help_visible = false;
}

fn fetch_repo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitFetchBinding>>,
    pages: Query<&GitState>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(state) = pages.get(page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: GitFetchRequest {
            path: repository.repo_root.clone(),
        },
    });
}

fn pull_repo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitPullBinding>>,
    pages: Query<&GitState>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(state) = pages.get(page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: GitPullRequest {
            path: repository.repo_root.clone(),
        },
    });
}

fn push_repo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitPushBinding>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok((state, controller)) = pages.get(page) else {
        return;
    };
    if !controller.operations.push {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: GitPushRequest {
            path: repository.repo_root.clone(),
        },
    });
}

fn refresh_repo(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<GitRefreshBinding>>,
    pages: Query<&GitState>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(state) = pages.get(page) else {
        return;
    };
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: GitRepositoryRequest::at(repository.repo_root.clone()),
    });
}

fn dispatch_file(
    trigger: On<CommandDispatch>,
    bindings: Query<&GitFileKeyBinding>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    commands.trigger(DispatchFileKey {
        page: trigger.event().invocation.caller,
        key: binding.0.to_string(),
    });
}

fn dispatch_branch(
    trigger: On<CommandDispatch>,
    bindings: Query<&GitBranchKeyBinding>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    commands.trigger(DispatchBranchKey {
        page: trigger.event().invocation.caller,
        key: binding.0.to_string(),
    });
}

fn dispatch_history(
    trigger: On<CommandDispatch>,
    bindings: Query<&GitHistoryKeyBinding>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    commands.trigger(DispatchHistoryKey {
        page: trigger.event().invocation.caller,
        key: binding.0.to_string(),
    });
}
