use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiStateWrite};

use crate::CommandInvocation;
use crate::event::{GitFetchRequest, GitPullRequest, GitPushRequest, GitRepositoryRequest};
use crate::state::{GitPageControllerState, GitPanel, GitSelectionReveal, GitUiState};

use super::super::state::GitState;
use super::SelectionRevealRevision;
use super::keyboard::{DispatchBranchKey, DispatchFileKey, DispatchHistoryKey, SelectionDirection};

pub const GIT_COMMAND_IDS: &[&str] = &[
    "git_select_next",
    "git_select_previous",
    "git_next_panel",
    "git_previous_panel",
    "git_panel_files",
    "git_panel_branches",
    "git_panel_commits",
    "git_panel_stash",
    "git_toggle_shortcut_help",
    "git_dismiss",
    "git_fetch",
    "git_pull",
    "git_push",
    "git_refresh",
    "git_toggle_stage",
    "git_stage_all",
    "git_stash_push",
    "git_amend",
    "git_discard",
    "git_checkout_branch",
    "git_rebase_branch",
    "git_merge_branch",
    "git_fast_forward_branch",
    "git_create_branch",
    "git_delete_branch",
    "git_checkout_commit",
    "git_cherry_pick_commit",
    "git_revert_commit",
    "git_stash_pop",
    "git_stash_drop",
];

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CommandInvocation>().add_systems(
            Update,
            (apply_navigation, apply_repository, apply_scoped_keys)
                .chain()
                .in_set(vmux_ecs::DomainSet::Domain),
        );
    }
}

fn apply_navigation(
    mut invocations: MessageReader<CommandInvocation>,
    mut pages: Query<(
        Option<&GitState>,
        Option<&mut GitPageControllerState>,
        Option<&mut SelectionRevealRevision>,
    )>,
    mut commands: Commands,
) {
    for invocation in invocations.read() {
        let page = invocation.page;
        let id = invocation.id.as_str();
        match id {
            "git_select_next" | "git_select_previous" => {
                if let Ok((Some(state), Some(mut controller), Some(mut revision))) =
                    pages.get_mut(page)
                {
                    let direction = if id == "git_select_next" {
                        SelectionDirection::Next
                    } else {
                        SelectionDirection::Previous
                    };
                    if let Ok(effect) = GitSelectionReveal::try_from((
                        &mut *controller,
                        direction,
                        state,
                        &mut *revision,
                    )) {
                        commands.trigger(UiStateWrite::<GitUiState>::from_event(page, &effect));
                    }
                }
            }
            "git_next_panel" | "git_previous_panel" => {
                if let Ok((_, Some(mut controller), _)) = pages.get_mut(page) {
                    let next = controller.focused_panel.next(id == "git_previous_panel");
                    controller.focused_panel = next;
                    if next != GitPanel::Commits {
                        controller.selected_commit.clear();
                    }
                }
            }
            "git_panel_files" | "git_panel_branches" | "git_panel_commits" | "git_panel_stash" => {
                if let Ok((_, Some(mut controller), _)) = pages.get_mut(page) {
                    let panel = match id {
                        "git_panel_branches" => GitPanel::Branches,
                        "git_panel_commits" => GitPanel::Commits,
                        "git_panel_stash" => GitPanel::Stash,
                        _ => GitPanel::Files,
                    };
                    controller.focused_panel = panel;
                    if panel != GitPanel::Commits {
                        controller.selected_commit.clear();
                    }
                }
            }
            "git_toggle_shortcut_help" => {
                if let Ok((_, Some(mut controller), _)) = pages.get_mut(page) {
                    controller.shortcut_help_visible = !controller.shortcut_help_visible;
                }
            }
            "git_dismiss" => {
                if let Ok((_, Some(mut controller), _)) = pages.get_mut(page) {
                    controller.confirm_discard.clear();
                    controller.shortcut_help_visible = false;
                }
            }
            _ => {}
        }
    }
}

fn apply_repository(
    mut invocations: MessageReader<CommandInvocation>,
    pages: Query<(Option<&GitState>, Option<&GitPageControllerState>)>,
    mut commands: Commands,
) {
    for invocation in invocations.read() {
        let page = invocation.page;
        let id = invocation.id.as_str();
        if !matches!(id, "git_fetch" | "git_pull" | "git_push" | "git_refresh") {
            continue;
        }
        let Ok((Some(state), controller)) = pages.get(page) else {
            continue;
        };
        let Some(repository) = state.snapshot.repository.as_ref() else {
            continue;
        };
        let path = repository.repo_root.clone();
        match id {
            "git_fetch" => commands.trigger(UiEvent {
                page,
                payload: GitFetchRequest { path },
            }),
            "git_pull" => commands.trigger(UiEvent {
                page,
                payload: GitPullRequest { path },
            }),
            "git_push" if controller.is_some_and(|ctrl| ctrl.operations.push) => {
                commands.trigger(UiEvent {
                    page,
                    payload: GitPushRequest { path },
                });
            }
            "git_refresh" => commands.trigger(UiEvent {
                page,
                payload: GitRepositoryRequest::at(path),
            }),
            _ => {}
        }
    }
}

fn apply_scoped_keys(mut invocations: MessageReader<CommandInvocation>, mut commands: Commands) {
    for invocation in invocations.read() {
        let page = invocation.page;
        let id = invocation.id.as_str();
        if let Some(key) = match id {
            "git_toggle_stage" => Some("Space"),
            "git_stage_all" => Some("a"),
            "git_stash_push" => Some("s"),
            "git_amend" => Some("A"),
            "git_discard" => Some("x"),
            _ => None,
        } {
            commands.trigger(DispatchFileKey {
                page,
                key: key.to_string(),
            });
            continue;
        }
        if let Some(key) = match id {
            "git_checkout_branch" => Some("c"),
            "git_rebase_branch" => Some("r"),
            "git_merge_branch" => Some("M"),
            "git_fast_forward_branch" => Some("f"),
            "git_create_branch" => Some("n"),
            "git_delete_branch" => Some("d"),
            _ => None,
        } {
            commands.trigger(DispatchBranchKey {
                page,
                key: key.to_string(),
            });
            continue;
        }
        if let Some(key) = match id {
            "git_checkout_commit" => Some("Space"),
            "git_cherry_pick_commit" => Some("C"),
            "git_revert_commit" => Some("t"),
            "git_stash_pop" => Some("g"),
            "git_stash_drop" => Some("d"),
            _ => None,
        } {
            commands.trigger(DispatchHistoryKey {
                page,
                key: key.to_string(),
            });
        }
    }
}
