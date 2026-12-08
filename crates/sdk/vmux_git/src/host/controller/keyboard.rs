use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::UiStateWrite;
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitAmendRequest, GitCheckoutCommitRequest, GitCherryPickRequest, GitCreateBranchRequest,
    GitFastForwardRequest, GitKeyRequest, GitMergeRequest, GitPanelSelectRequest, GitRebaseRequest,
    GitRepositorySnapshot, GitRevertRequest, GitShortcutHelpRequest, GitStageAllRequest,
    GitStageRequest, GitStashDropRequest, GitStashPopRequest, GitStashPushRequest,
    GitUnstageRequest,
};
use crate::state::{
    GitBranchPrompt, GitPageControllerState, GitPanel, GitSelectionReveal, GitUiState,
};

use super::super::state::GitState;
use super::SelectionRevealRevision;

pub(super) struct KeyboardPlugin;

impl Plugin for KeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<(
            GitKeyRequest,
            GitPanelSelectRequest,
            GitShortcutHelpRequest,
        )>())
        .add_observer(key_request)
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

struct ControllerKeyboard<'a>(&'a mut GitPageControllerState);

impl ControllerKeyboard<'_> {
    fn move_selection(
        &mut self,
        direction: SelectionDirection,
        state: &GitState,
        revision: &mut SelectionRevealRevision,
    ) -> Option<GitSelectionReveal> {
        let repository = crate::host::state::GitStateOps(state).repository()?;
        let id = match self.0.focused_panel {
            GitPanel::Files => self.move_file_selection(direction, repository),
            GitPanel::Branches => {
                self.move_branch_file_selection(direction, &state.snapshot.branch_files)
            }
            GitPanel::Commits => {
                super::ControllerHistory(self.0).move_commit_selection(direction, repository)
            }
            GitPanel::Stash => {
                super::ControllerHistory(self.0).move_stash_selection(direction, repository)
            }
        }?;
        revision.0 = revision.0.wrapping_add(1).max(1);
        Some(GitSelectionReveal {
            id,
            revision: revision.0,
        })
    }

    fn move_file_selection(
        &mut self,
        direction: SelectionDirection,
        repository: &GitRepositorySnapshot,
    ) -> Option<String> {
        let len = repository.files.len();
        if len == 0 {
            return None;
        }
        let current = repository
            .files
            .iter()
            .position(|entry| entry.path_bytes == self.0.selected_path_bytes)
            .unwrap_or(direction.fallback(len));
        let index = direction.index(current, len);
        let entry = &repository.files[index];
        self.0.selected_path.clone_from(&entry.path);
        self.0.selected_path_bytes.clone_from(&entry.path_bytes);
        self.0.selected_abs_path = Path::new(&repository.repo_root)
            .join(&entry.path)
            .to_string_lossy()
            .into_owned();
        let section = if entry.staged { "staged" } else { "unstaged" };
        Some(format!("git-file-{section}-row-{index}"))
    }

    fn move_branch_file_selection(
        &mut self,
        direction: SelectionDirection,
        files: &[crate::event::GitBranchFileEntry],
    ) -> Option<String> {
        let len = files.len();
        if len == 0 {
            return None;
        }
        let current = files
            .iter()
            .position(|entry| entry.path_bytes == self.0.selected_branch_path_bytes)
            .unwrap_or(direction.fallback(len));
        let index = direction.index(current, len);
        self.0.selected_branch_path.clone_from(&files[index].path);
        self.0
            .selected_branch_path_bytes
            .clone_from(&files[index].path_bytes);
        Some(files[index].row_id())
    }
}

#[derive(SystemParam)]
struct FileKeyDispatcher<'w, 's> {
    commands: Commands<'w, 's>,
}

impl FileKeyDispatcher<'_, '_> {
    fn dispatch(
        &mut self,
        controller: &mut GitPageControllerState,
        webview: Entity,
        key: &str,
        repository: &GitRepositorySnapshot,
    ) {
        match key {
            "a" if controller.operations.stage_all => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitStageAllRequest {
                    path: repository.repo_root.clone(),
                },
            }),
            "s" if controller.operations.stash => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitStashPushRequest {
                    repo_root: repository.repo_root.clone(),
                },
            }),
            "A" if controller.operations.amend => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitAmendRequest {
                    repo_root: repository.repo_root.clone(),
                },
            }),
            " " | "Space" if controller.operations.toggle_stage => {
                let Some(entry) = repository
                    .files
                    .iter()
                    .find(|entry| entry.path_bytes == controller.selected_path_bytes)
                else {
                    return;
                };
                let path = Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned();
                if entry.unstaged {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload: GitStageRequest {
                            repo_root: repository.repo_root.clone(),
                            path,
                            path_bytes: entry.path_bytes.clone(),
                        },
                    });
                } else if entry.staged {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload: GitUnstageRequest {
                            repo_root: repository.repo_root.clone(),
                            path,
                            path_bytes: entry.path_bytes.clone(),
                        },
                    });
                }
            }
            "x" if controller.operations.discard => {
                let selected = controller.selected_path_bytes.clone();
                if let Some(payload) =
                    super::ControllerHistory(controller).discard_file(&selected, repository)
                {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload,
                    });
                }
            }
            _ => {}
        }
    }
}

#[derive(SystemParam)]
struct BranchKeyDispatcher<'w, 's> {
    commands: Commands<'w, 's>,
}

impl BranchKeyDispatcher<'_, '_> {
    fn dispatch(
        &mut self,
        controller: &mut GitPageControllerState,
        webview: Entity,
        key: &str,
        repository: &GitRepositorySnapshot,
    ) {
        match key {
            "c" if controller.operations.checkout_branch => {
                let Some(checkout) = controller.operations.branch_checkout.clone() else {
                    return;
                };
                if checkout.start_point.is_empty() {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload: ProjectActivateRequest {
                            path: repository.repo_root.clone(),
                            branch: checkout.branch,
                            checkout: checkout.checkout,
                            pane_id: None,
                        },
                    });
                } else {
                    self.commands.trigger(UiEvent {
                        page: webview,
                        payload: GitCreateBranchRequest {
                            repo_root: repository.repo_root.clone(),
                            branch: checkout.branch,
                            start_point: checkout.start_point,
                        },
                    });
                }
            }
            "r" if controller.operations.rebase => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitRebaseRequest {
                    repo_root: repository.repo_root.clone(),
                    branch: controller.selected_branch.clone(),
                },
            }),
            "M" if controller.operations.merge => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitMergeRequest {
                    repo_root: repository.repo_root.clone(),
                    branch: controller.selected_branch.clone(),
                },
            }),
            "f" if controller.operations.fast_forward => self.commands.trigger(UiEvent {
                page: webview,
                payload: GitFastForwardRequest {
                    repo_root: repository.repo_root.clone(),
                    branch: controller.selected_branch.clone(),
                },
            }),
            "n" if controller.operations.create_branch => {
                let base = controller.selected_branch.clone();
                super::ControllerUrl(controller)
                    .open_branch_prompt(GitBranchPrompt::Create { base });
            }
            "d" if controller.operations.delete_branch => {
                let branch = controller.selected_branch.clone();
                super::ControllerUrl(controller)
                    .open_branch_prompt(GitBranchPrompt::Delete { branch });
            }
            _ => {}
        }
    }
}

#[derive(SystemParam)]
struct HistoryKeyDispatcher<'w, 's> {
    commands: Commands<'w, 's>,
}

impl HistoryKeyDispatcher<'_, '_> {
    fn dispatch(
        &mut self,
        controller: &GitPageControllerState,
        webview: Entity,
        key: &str,
        repository: &GitRepositorySnapshot,
    ) {
        match (controller.focused_panel, key) {
            (GitPanel::Commits, " " | "Space") if controller.operations.checkout_commit => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: GitCheckoutCommitRequest {
                        repo_root: repository.repo_root.clone(),
                        commit: controller.selected_commit.clone(),
                    },
                });
            }
            (GitPanel::Commits, "C" | "V") if controller.operations.cherry_pick => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: GitCherryPickRequest {
                        repo_root: repository.repo_root.clone(),
                        commit: controller.selected_commit.clone(),
                    },
                });
            }
            (GitPanel::Commits, "t") if controller.operations.revert_commit => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: GitRevertRequest {
                        repo_root: repository.repo_root.clone(),
                        commit: controller.selected_commit.clone(),
                    },
                });
            }
            (GitPanel::Stash, "g") if controller.operations.stash_pop => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: GitStashPopRequest {
                        repo_root: repository.repo_root.clone(),
                        reference: controller.selected_stash.clone(),
                    },
                });
            }
            (GitPanel::Stash, "d") if controller.operations.stash_drop => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: GitStashDropRequest {
                        repo_root: repository.repo_root.clone(),
                        reference: controller.selected_stash.clone(),
                    },
                });
            }
            _ => {}
        }
    }
}

fn key_request(
    trigger: On<UiEvent<GitKeyRequest>>,
    mut pages: Query<(
        &GitState,
        &mut GitPageControllerState,
        &mut SelectionRevealRevision,
    )>,
    mut file_keys: FileKeyDispatcher,
    mut branch_keys: BranchKeyDispatcher,
    mut history_keys: HistoryKeyDispatcher,
) {
    let webview = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((state, mut controller, mut revision)) = pages.get_mut(webview) else {
        return;
    };
    let previous = controller.clone();
    let current = controller.bypass_change_detection();
    if let Some(direction) = SelectionDirection::from_key(request) {
        if let Some(effect) =
            ControllerKeyboard(current).move_selection(direction, state, &mut revision)
        {
            file_keys
                .commands
                .trigger(UiStateWrite::<GitUiState>::from_event(webview, &effect));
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
        super::ControllerUrl(current).select_panel(next);
    } else if let Some(panel) = GitPanel::from_key(&request.key) {
        super::ControllerUrl(current).select_panel(panel);
    } else if let Some(repository) = crate::host::state::GitStateOps(state).repository() {
        match current.focused_panel {
            GitPanel::Files => {
                file_keys.dispatch(current, webview, &request.key, repository);
            }
            GitPanel::Branches => {
                branch_keys.dispatch(current, webview, &request.key, repository);
            }
            GitPanel::Commits | GitPanel::Stash => {
                history_keys.dispatch(current, webview, &request.key, repository);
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
    super::ControllerUrl(&mut controller).select_panel(trigger.event().payload.panel);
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
