use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::UiStateWrite;
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitAmendRequest, GitCheckoutCommitRequest, GitCherryPickRequest, GitCreateBranchRequest,
    GitDiscardRequest, GitFastForwardRequest, GitKeyRequest, GitMergeRequest,
    GitPanelSelectRequest, GitRebaseRequest, GitRevertRequest, GitShortcutHelpRequest,
    GitStageAllRequest, GitStageRequest, GitStashDropRequest, GitStashPopRequest,
    GitStashPushRequest, GitUnstageRequest,
};
use crate::state::{
    GitBranchPrompt, GitPageControllerState, GitPanel, GitSelectionReveal, GitUiState,
};

use super::super::state::GitState;
use super::{GitPageController, GitPageControllerReadOnly, SelectionRevealRevision};

pub(super) struct KeyboardPlugin;

impl Plugin for KeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitKeyRequest,
            GitPanelSelectRequest,
            GitShortcutHelpRequest,
        )>())
        .add_observer(key_request)
        .add_observer(dispatch_file_key)
        .add_observer(dispatch_branch_key)
        .add_observer(dispatch_history_key)
        .add_observer(panel_select_request)
        .add_observer(shortcut_help_request);
    }
}

#[derive(Clone, Copy)]
pub(super) enum SelectionDirection {
    Next,
    Previous,
}

impl SelectionDirection {
    fn from_key(request: &GitKeyRequest) -> Option<Self> {
        if request.modifiers.alt || request.modifiers.super_key || request.modifiers.shift {
            return None;
        }
        if request.modifiers.ctrl {
            return match request.code.as_str() {
                "KeyN" | "KeyJ" => Some(Self::Next),
                "KeyP" | "KeyK" => Some(Self::Previous),
                _ => None,
            };
        }
        match (request.code.as_str(), request.key.as_str()) {
            ("ArrowDown", _) | (_, "j") => Some(Self::Next),
            ("ArrowUp", _) | (_, "k") => Some(Self::Previous),
            _ => None,
        }
    }

    pub(super) fn fallback(self, len: usize) -> usize {
        match self {
            Self::Next => len - 1,
            Self::Previous => 0,
        }
    }

    pub(super) fn index(self, current: usize, len: usize) -> usize {
        match self {
            Self::Next => (current + 1) % len,
            Self::Previous => (current + len - 1) % len,
        }
    }
}

impl
    TryFrom<(
        &mut GitPageControllerState,
        SelectionDirection,
        &GitState,
        &mut SelectionRevealRevision,
    )> for GitSelectionReveal
{
    type Error = ();

    fn try_from(
        (controller, direction, state, revision): (
            &mut GitPageControllerState,
            SelectionDirection,
            &GitState,
            &mut SelectionRevealRevision,
        ),
    ) -> Result<Self, Self::Error> {
        let repository = state.snapshot.repository.as_ref().ok_or(())?;
        let id = match controller.focused_panel {
            GitPanel::Files => {
                let len = repository.files.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .files
                    .iter()
                    .position(|entry| entry.path_bytes == controller.selected_path_bytes)
                    .unwrap_or(direction.fallback(len));
                let index = direction.index(current, len);
                let entry = &repository.files[index];
                controller.selected_path.clone_from(&entry.path);
                controller.selected_path_bytes.clone_from(&entry.path_bytes);
                controller.selected_abs_path = Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned();
                let section = if entry.staged { "staged" } else { "unstaged" };
                format!("git-file-{section}-row-{index}")
            }
            GitPanel::Branches => {
                let files = &state.snapshot.branch_files;
                let len = files.len();
                if len == 0 {
                    return Err(());
                }
                let current = files
                    .iter()
                    .position(|entry| entry.path_bytes == controller.selected_branch_path_bytes)
                    .unwrap_or(direction.fallback(len));
                let index = direction.index(current, len);
                controller
                    .selected_branch_path
                    .clone_from(&files[index].path);
                controller
                    .selected_branch_path_bytes
                    .clone_from(&files[index].path_bytes);
                files[index].row_id()
            }
            GitPanel::Commits | GitPanel::Stash => {
                return Self::try_from((controller, direction, repository, revision));
            }
        };
        revision.0 = revision.0.wrapping_add(1).max(1);
        Ok(Self {
            id,
            revision: revision.0,
        })
    }
}

#[derive(EntityEvent)]
pub(super) struct DispatchFileKey {
    #[event_target]
    pub(super) page: Entity,
    pub(super) key: String,
}

#[derive(EntityEvent)]
pub(super) struct DispatchBranchKey {
    #[event_target]
    pub(super) page: Entity,
    pub(super) key: String,
}

#[derive(EntityEvent)]
pub(super) struct DispatchHistoryKey {
    #[event_target]
    pub(super) page: Entity,
    pub(super) key: String,
}

fn dispatch_file_key(
    trigger: On<DispatchFileKey>,
    mut pages: Query<GitPageController>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let previous = page.controller.clone();
    let current = page.controller.bypass_change_detection();
    match trigger.event().key.as_str() {
        "a" if current.operations.stage_all => commands.trigger(UiEvent {
            page: webview,
            payload: GitStageAllRequest {
                path: repository.repo_root.clone(),
            },
        }),
        "s" if current.operations.stash => commands.trigger(UiEvent {
            page: webview,
            payload: GitStashPushRequest {
                repo_root: repository.repo_root.clone(),
            },
        }),
        "A" if current.operations.amend => commands.trigger(UiEvent {
            page: webview,
            payload: GitAmendRequest {
                repo_root: repository.repo_root.clone(),
            },
        }),
        " " | "Space" if current.operations.toggle_stage => {
            let Some(entry) = repository
                .files
                .iter()
                .find(|entry| entry.path_bytes == current.selected_path_bytes)
            else {
                return;
            };
            let path = Path::new(&repository.repo_root)
                .join(&entry.path)
                .to_string_lossy()
                .into_owned();
            if entry.unstaged {
                commands.trigger(UiEvent {
                    page: webview,
                    payload: GitStageRequest {
                        repo_root: repository.repo_root.clone(),
                        path,
                        path_bytes: entry.path_bytes.clone(),
                    },
                });
            } else if entry.staged {
                commands.trigger(UiEvent {
                    page: webview,
                    payload: GitUnstageRequest {
                        repo_root: repository.repo_root.clone(),
                        path,
                        path_bytes: entry.path_bytes.clone(),
                    },
                });
            }
        }
        "x" if current.operations.discard => {
            let Some(entry) = repository.files.iter().find(|entry| {
                entry.path_bytes == current.selected_path_bytes && entry.can_discard()
            }) else {
                return;
            };
            current.focused_panel = GitPanel::Files;
            if current.confirm_discard == entry.path_bytes {
                current.confirm_discard.clear();
                commands.trigger(UiEvent {
                    page: webview,
                    payload: GitDiscardRequest {
                        repo_root: repository.repo_root.clone(),
                        path: Path::new(&repository.repo_root)
                            .join(&entry.path)
                            .to_string_lossy()
                            .into_owned(),
                        path_bytes: entry.path_bytes.clone(),
                    },
                });
            } else {
                current.confirm_discard.clone_from(&entry.path_bytes);
            }
        }
        _ => {}
    }
    if *page.controller != previous {
        page.controller.set_changed();
    }
}

fn dispatch_branch_key(
    trigger: On<DispatchBranchKey>,
    mut pages: Query<GitPageController>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut page) = pages.get_mut(webview) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    let previous = page.controller.clone();
    let current = page.controller.bypass_change_detection();
    match trigger.event().key.as_str() {
        "c" if current.operations.checkout_branch => {
            let Some(checkout) = current.operations.branch_checkout.clone() else {
                return;
            };
            if checkout.start_point.is_empty() {
                commands.trigger(UiEvent {
                    page: webview,
                    payload: ProjectActivateRequest {
                        path: repository.repo_root.clone(),
                        branch: checkout.branch,
                        checkout: checkout.checkout,
                        pane_id: None,
                    },
                });
            } else {
                commands.trigger(UiEvent {
                    page: webview,
                    payload: GitCreateBranchRequest {
                        repo_root: repository.repo_root.clone(),
                        branch: checkout.branch,
                        start_point: checkout.start_point,
                    },
                });
            }
        }
        "r" if current.operations.rebase => commands.trigger(UiEvent {
            page: webview,
            payload: GitRebaseRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "M" if current.operations.merge => commands.trigger(UiEvent {
            page: webview,
            payload: GitMergeRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "f" if current.operations.fast_forward => commands.trigger(UiEvent {
            page: webview,
            payload: GitFastForwardRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "n" if current.operations.create_branch => {
            let base = current.selected_branch.clone();
            current.branch_prompt = Some(GitBranchPrompt::Create { base });
            current.branch_draft.clear();
        }
        "d" if current.operations.delete_branch => {
            let branch = current.selected_branch.clone();
            current.branch_prompt = Some(GitBranchPrompt::Delete { branch });
            current.branch_draft.clear();
        }
        _ => {}
    }
    if *page.controller != previous {
        page.controller.set_changed();
    }
}

fn dispatch_history_key(
    trigger: On<DispatchHistoryKey>,
    pages: Query<GitPageControllerReadOnly>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    let Some(repository) = page.state.snapshot.repository.as_ref() else {
        return;
    };
    match (page.controller.focused_panel, trigger.event().key.as_str()) {
        (GitPanel::Commits, " " | "Space") if page.controller.operations.checkout_commit => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitCheckoutCommitRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (GitPanel::Commits, "C" | "V") if page.controller.operations.cherry_pick => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitCherryPickRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (GitPanel::Commits, "t") if page.controller.operations.revert_commit => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitRevertRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (GitPanel::Stash, "g") if page.controller.operations.stash_pop => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitStashPopRequest {
                    repo_root: repository.repo_root.clone(),
                    reference: page.controller.selected_stash.clone(),
                },
            });
        }
        (GitPanel::Stash, "d") if page.controller.operations.stash_drop => {
            commands.trigger(UiEvent {
                page: webview,
                payload: GitStashDropRequest {
                    repo_root: repository.repo_root.clone(),
                    reference: page.controller.selected_stash.clone(),
                },
            });
        }
        _ => {}
    }
}

fn key_request(
    trigger: On<UiEvent<GitKeyRequest>>,
    mut pages: Query<(
        &GitState,
        &mut GitPageControllerState,
        &mut SelectionRevealRevision,
    )>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((state, mut controller, mut revision)) = pages.get_mut(webview) else {
        return;
    };
    let previous = controller.clone();
    let current = controller.bypass_change_detection();
    if let Some(direction) = SelectionDirection::from_key(request) {
        if let Ok(effect) =
            GitSelectionReveal::try_from((current, direction, state, &mut *revision))
        {
            commands.trigger(UiStateWrite::<GitUiState>::from_event(webview, &effect));
        }
        if *controller != previous {
            controller.set_changed();
        }
        return;
    }
    if request.repeat
        || request.modifiers.ctrl
        || request.modifiers.alt
        || request.modifiers.super_key
    {
        return;
    }
    if request.key == "Escape" {
        current.confirm_discard.clear();
        current.shortcut_help_visible = false;
    } else if request.key == "?" {
        current.shortcut_help_visible = !current.shortcut_help_visible;
    } else if request.key == "Tab" {
        let next = current.focused_panel.next(request.modifiers.shift);
        current.focused_panel = next;
        if next != GitPanel::Commits {
            current.selected_commit.clear();
        }
    } else if let Some(panel) = GitPanel::from_key(&request.key) {
        current.focused_panel = panel;
        if panel != GitPanel::Commits {
            current.selected_commit.clear();
        }
    } else if state.snapshot.repository.is_some() {
        let key = request.key.clone();
        match current.focused_panel {
            GitPanel::Files => commands.trigger(DispatchFileKey { page: webview, key }),
            GitPanel::Branches => commands.trigger(DispatchBranchKey { page: webview, key }),
            GitPanel::Commits | GitPanel::Stash => {
                commands.trigger(DispatchHistoryKey { page: webview, key });
            }
        }
    }
    if *controller != previous {
        controller.set_changed();
    }
}

fn panel_select_request(
    trigger: On<UiEvent<GitPanelSelectRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let panel = trigger.event().payload.panel;
    controller.focused_panel = panel;
    if panel != GitPanel::Commits {
        controller.selected_commit.clear();
    }
}

fn shortcut_help_request(
    trigger: On<UiEvent<GitShortcutHelpRequest>>,
    mut pages: Query<&mut GitPageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.shortcut_help_visible = trigger.event().payload.visible;
}
