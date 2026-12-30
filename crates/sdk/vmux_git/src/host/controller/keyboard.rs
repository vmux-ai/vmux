use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::space::ProjectActivateRequest;
use vmux_ecs::UiStateWrite;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    AmendRequest, CheckoutCommitRequest, CherryPickRequest, CreateBranchRequest, DiscardRequest,
    FastForwardRequest, FileStatus, KeyRequest, MergeRequest, PanelSelectRequest, RebaseRequest,
    RevertRequest, ShortcutHelpRequest, StageAllRequest, StageRequest, StashDropRequest,
    StashPopRequest, StashPushRequest, UnstageRequest,
};
use crate::state::{BranchPrompt, PageControllerState, Panel, RepositoryUiState, SelectionReveal};

use super::super::state::GitState;
use super::{GitPageController, GitPageControllerReadOnly, SelectionRevealRevision};

pub(super) struct KeyboardPlugin;

impl Plugin for KeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            KeyRequest,
            PanelSelectRequest,
            ShortcutHelpRequest,
        )>())
        .add_observer(key_request)
        .add_observer(apply_file_key)
        .add_observer(apply_branch_key)
        .add_observer(apply_history_key)
        .add_observer(panel_select_request)
        .add_observer(shortcut_help_request);
    }
}

#[derive(Clone, Copy)]
pub(super) enum SelectionDirection {
    Next,
    Previous,
}

impl TryFrom<&KeyRequest> for SelectionDirection {
    type Error = ();

    fn try_from(request: &KeyRequest) -> Result<Self, Self::Error> {
        if request.modifiers.alt || request.modifiers.super_key || request.modifiers.shift {
            return Err(());
        }
        if request.modifiers.ctrl {
            return match request.code.as_str() {
                "KeyN" | "KeyJ" => Ok(Self::Next),
                "KeyP" | "KeyK" => Ok(Self::Previous),
                _ => Err(()),
            };
        }
        match (request.code.as_str(), request.key.as_str()) {
            ("ArrowDown", _) | (_, "j") => Ok(Self::Next),
            ("ArrowUp", _) | (_, "k") => Ok(Self::Previous),
            _ => Err(()),
        }
    }
}

impl
    TryFrom<(
        &mut PageControllerState,
        SelectionDirection,
        &GitState,
        &mut SelectionRevealRevision,
    )> for SelectionReveal
{
    type Error = ();

    fn try_from(
        (controller, direction, state, revision): (
            &mut PageControllerState,
            SelectionDirection,
            &GitState,
            &mut SelectionRevealRevision,
        ),
    ) -> Result<Self, Self::Error> {
        let repository = state.snapshot.repository.as_ref().ok_or(())?;
        let id = match controller.focused_panel {
            Panel::Files => {
                let len = repository.files.len();
                if len == 0 {
                    return Err(());
                }
                let current = repository
                    .files
                    .iter()
                    .position(|entry| entry.path_bytes == controller.selected_path_bytes);
                let index = match (direction, current) {
                    (SelectionDirection::Next, Some(current)) => (current + 1) % len,
                    (SelectionDirection::Next, None) => 0,
                    (SelectionDirection::Previous, Some(current)) => (current + len - 1) % len,
                    (SelectionDirection::Previous, None) => len - 1,
                };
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
            Panel::Branches => {
                let files = &state.snapshot.branch_files;
                let len = files.len();
                if len == 0 {
                    return Err(());
                }
                let current = files
                    .iter()
                    .position(|entry| entry.path_bytes == controller.selected_branch_path_bytes);
                let index = match (direction, current) {
                    (SelectionDirection::Next, Some(current)) => (current + 1) % len,
                    (SelectionDirection::Next, None) => 0,
                    (SelectionDirection::Previous, Some(current)) => (current + len - 1) % len,
                    (SelectionDirection::Previous, None) => len - 1,
                };
                controller
                    .selected_branch_path
                    .clone_from(&files[index].path);
                controller
                    .selected_branch_path_bytes
                    .clone_from(&files[index].path_bytes);
                String::from(&files[index])
            }
            Panel::Commits | Panel::Stash => {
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

fn apply_file_key(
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
            payload: StageAllRequest {
                path: repository.repo_root.clone(),
            },
        }),
        "s" if current.operations.stash => commands.trigger(UiEvent {
            page: webview,
            payload: StashPushRequest {
                repo_root: repository.repo_root.clone(),
            },
        }),
        "A" if current.operations.amend => commands.trigger(UiEvent {
            page: webview,
            payload: AmendRequest {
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
                    payload: StageRequest {
                        repo_root: repository.repo_root.clone(),
                        path,
                        path_bytes: entry.path_bytes.clone(),
                    },
                });
            } else if entry.staged {
                commands.trigger(UiEvent {
                    page: webview,
                    payload: UnstageRequest {
                        repo_root: repository.repo_root.clone(),
                        path,
                        path_bytes: entry.path_bytes.clone(),
                    },
                });
            }
        }
        "x" if current.operations.discard => {
            let Some(entry) = repository.files.iter().find(|entry| {
                entry.path_bytes == current.selected_path_bytes
                    && entry.unstaged
                    && entry.status != FileStatus::Untracked
            }) else {
                return;
            };
            current.focused_panel = Panel::Files;
            if current.confirm_discard == entry.path_bytes {
                current.confirm_discard.clear();
                commands.trigger(UiEvent {
                    page: webview,
                    payload: DiscardRequest {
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

fn apply_branch_key(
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
                    payload: CreateBranchRequest {
                        repo_root: repository.repo_root.clone(),
                        branch: checkout.branch,
                        start_point: checkout.start_point,
                    },
                });
            }
        }
        "r" if current.operations.rebase => commands.trigger(UiEvent {
            page: webview,
            payload: RebaseRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "M" if current.operations.merge => commands.trigger(UiEvent {
            page: webview,
            payload: MergeRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "f" if current.operations.fast_forward => commands.trigger(UiEvent {
            page: webview,
            payload: FastForwardRequest {
                repo_root: repository.repo_root.clone(),
                branch: current.selected_branch.clone(),
            },
        }),
        "n" if current.operations.create_branch => {
            let base = current.selected_branch.clone();
            current.branch_prompt = Some(BranchPrompt::Create { base });
            current.branch_draft.clear();
        }
        "d" if current.operations.delete_branch => {
            let branch = current.selected_branch.clone();
            current.branch_prompt = Some(BranchPrompt::Delete { branch });
            current.branch_draft.clear();
        }
        _ => {}
    }
    if *page.controller != previous {
        page.controller.set_changed();
    }
}

fn apply_history_key(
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
        (Panel::Commits, " " | "Space") if page.controller.operations.checkout_commit => {
            commands.trigger(UiEvent {
                page: webview,
                payload: CheckoutCommitRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (Panel::Commits, "C" | "V") if page.controller.operations.cherry_pick => {
            commands.trigger(UiEvent {
                page: webview,
                payload: CherryPickRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (Panel::Commits, "t") if page.controller.operations.revert_commit => {
            commands.trigger(UiEvent {
                page: webview,
                payload: RevertRequest {
                    repo_root: repository.repo_root.clone(),
                    commit: page.controller.selected_commit.clone(),
                },
            });
        }
        (Panel::Stash, "g") if page.controller.operations.stash_pop => {
            commands.trigger(UiEvent {
                page: webview,
                payload: StashPopRequest {
                    repo_root: repository.repo_root.clone(),
                    reference: page.controller.selected_stash.clone(),
                },
            });
        }
        (Panel::Stash, "d") if page.controller.operations.stash_drop => {
            commands.trigger(UiEvent {
                page: webview,
                payload: StashDropRequest {
                    repo_root: repository.repo_root.clone(),
                    reference: page.controller.selected_stash.clone(),
                },
            });
        }
        _ => {}
    }
}

fn key_request(
    trigger: On<UiEvent<KeyRequest>>,
    mut pages: Query<(
        &GitState,
        &mut PageControllerState,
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
    if let Ok(direction) = SelectionDirection::try_from(request) {
        if let Ok(effect) = SelectionReveal::try_from((current, direction, state, &mut *revision)) {
            commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
                webview, &effect,
            ));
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
        let next = Panel::from((current.focused_panel, request.modifiers.shift));
        current.focused_panel = next;
        if next != Panel::Commits {
            current.selected_commit.clear();
        }
    } else if let Ok(panel) = Panel::try_from(request.key.as_str()) {
        current.focused_panel = panel;
        if panel != Panel::Commits {
            current.selected_commit.clear();
        }
    } else if state.snapshot.repository.is_some() {
        let key = request.key.clone();
        match current.focused_panel {
            Panel::Files => commands.trigger(DispatchFileKey { page: webview, key }),
            Panel::Branches => commands.trigger(DispatchBranchKey { page: webview, key }),
            Panel::Commits | Panel::Stash => {
                commands.trigger(DispatchHistoryKey { page: webview, key });
            }
        }
    }
    if *controller != previous {
        controller.set_changed();
    }
}

fn panel_select_request(
    trigger: On<UiEvent<PanelSelectRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let panel = trigger.event().payload.panel;
    controller.focused_panel = panel;
    if panel != Panel::Commits {
        controller.selected_commit.clear();
    }
}

fn shortcut_help_request(
    trigger: On<UiEvent<ShortcutHelpRequest>>,
    mut pages: Query<&mut PageControllerState>,
) {
    let Ok(mut controller) = pages.get_mut(trigger.event().page) else {
        return;
    };
    controller.shortcut_help_visible = trigger.event().payload.visible;
}
