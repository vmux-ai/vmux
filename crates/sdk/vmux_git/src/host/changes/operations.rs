use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{
    GitAmendRequest, GitCheckoutCommitRequest, GitCherryPickRequest, GitCreateBranchRequest,
    GitDeleteBranchRequest, GitFastForwardRequest, GitMergeRequest, GitOperationRequests,
    GitRebaseRequest, GitRevertRequest, GitStashDropRequest, GitStashPopRequest,
    GitStashPushRequest,
};

use super::super::controller::PendingBranchCheckout;
use super::super::job::{
    AmendJob, CheckoutCommitJob, CherryPickJob, CreateBranchJob, DeleteBranchJob, FastForwardJob,
    MergeJob, RebaseJob, RevertJob, StashDropJob, StashPopJob, StashPushJob,
};
use super::super::job_runner::GitJob;
use super::super::repository::GitRepository;
use super::super::state::GitState;
use crate::state::GitPageControllerState;

pub(super) struct OperationChangesPlugin;

impl Plugin for OperationChangesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<GitOperationRequests>())
            .add_observer(amend_request)
            .add_observer(checkout_commit_request)
            .add_observer(cherry_pick_request)
            .add_observer(create_branch_request)
            .add_observer(delete_branch_request)
            .add_observer(fast_forward_request)
            .add_observer(merge_request)
            .add_observer(rebase_request)
            .add_observer(revert_request)
            .add_observer(stash_drop_request)
            .add_observer(stash_pop_request)
            .add_observer(stash_push_request);
    }
}

fn amend_request(
    trigger: On<UiEvent<GitAmendRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state
        .snapshot
        .repository
        .as_ref()
        .filter(|_| controller.operations.amend)
    else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        AmendJob,
    ));
}

fn checkout_commit_request(
    trigger: On<UiEvent<GitCheckoutCommitRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.checkout_commit || controller.selected_commit != request.commit {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        CheckoutCommitJob {
            commit: request.commit.clone(),
        },
    ));
}

fn cherry_pick_request(
    trigger: On<UiEvent<GitCherryPickRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.cherry_pick || controller.selected_commit != request.commit {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        CherryPickJob {
            commit: request.commit.clone(),
        },
    ));
}

fn create_branch_request(
    trigger: On<UiEvent<GitCreateBranchRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut pending: Query<&mut PendingBranchCheckout>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let branch = request.branch.trim();
    if branch.is_empty() {
        return;
    }
    let from_local =
        controller.operations.create_branch && controller.selected_branch == request.start_point;
    let from_remote = controller
        .operations
        .branch_checkout
        .as_ref()
        .is_some_and(|checkout| {
            !checkout.start_point.is_empty()
                && checkout.branch == branch
                && checkout.start_point == request.start_point
        });
    if !from_local && !from_remote {
        return;
    }
    if let Ok(mut pending) = pending.get_mut(entity) {
        pending.0 = branch.to_string();
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        CreateBranchJob {
            branch: branch.to_string(),
            start_point: request.start_point.clone(),
        },
    ));
}

fn delete_branch_request(
    trigger: On<UiEvent<GitDeleteBranchRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if controller.selected_branch != request.branch || !controller.operations.delete_branch {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        DeleteBranchJob {
            branch: request.branch.clone(),
        },
    ));
}

fn fast_forward_request(
    trigger: On<UiEvent<GitFastForwardRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.fast_forward || controller.selected_branch != request.branch {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        FastForwardJob {
            branch: request.branch.clone(),
        },
    ));
}

fn merge_request(
    trigger: On<UiEvent<GitMergeRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.merge || controller.selected_branch != request.branch {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        MergeJob {
            branch: request.branch.clone(),
        },
    ));
}

fn rebase_request(
    trigger: On<UiEvent<GitRebaseRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.rebase || controller.selected_branch != request.branch {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        RebaseJob {
            branch: request.branch.clone(),
        },
    ));
}

fn revert_request(
    trigger: On<UiEvent<GitRevertRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if controller.selected_commit != request.commit || !controller.operations.revert_commit {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        RevertJob {
            commit: request.commit.clone(),
        },
    ));
}

fn stash_drop_request(
    trigger: On<UiEvent<GitStashDropRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if controller.selected_stash != request.reference || !controller.operations.stash_drop {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        StashDropJob {
            reference: request.reference.clone(),
        },
    ));
}

fn stash_pop_request(
    trigger: On<UiEvent<GitStashPopRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    if !controller.operations.stash_pop || controller.selected_stash != request.reference {
        return;
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        StashPopJob {
            reference: request.reference.clone(),
        },
    ));
}

fn stash_push_request(
    trigger: On<UiEvent<GitStashPushRequest>>,
    pages: Query<(&GitState, &GitPageControllerState)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((state, controller)) = pages.get(entity) else {
        return;
    };
    if state.snapshot.loading {
        return;
    }
    let Some(repository) = state
        .snapshot
        .repository
        .as_ref()
        .filter(|_| controller.operations.stash)
    else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        StashPushJob,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{GitBranchEntry, GitBranchSubmitRequest, GitRepositorySnapshot};
    use crate::host::controller::ControllerPlugin;
    use crate::host::state::GitState;
    use crate::state::{
        GitBranchCollection, GitBranchPrompt, GitCatalogProgress, GitPageControllerState,
        GitPageSnapshot, GitPanel,
    };

    fn sample_repository() -> GitRepositorySnapshot {
        GitRepositorySnapshot {
            path: "/tmp/repo".to_string(),
            repo_root: "/tmp/repo".to_string(),
            repo_name: "repo".to_string(),
            is_worktree: false,
            branch: "main".to_string(),
            base_ref: String::new(),
            upstream: String::new(),
            ahead: 0,
            behind: 0,
            files: Vec::new(),
            commits: Vec::new(),
            branches: vec![GitBranchEntry {
                name: "main".to_string(),
                current: true,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            }],
            remote_branches: vec![GitBranchEntry {
                name: "origin/topic".to_string(),
                current: false,
                upstream: String::new(),
                checkout: String::new(),
                short_sha: String::new(),
                ahead: 0,
                behind: 0,
                changed_files: 0,
                insertions: 0,
                deletions: 0,
            }],
            tags: Vec::new(),
            stashes: Vec::new(),
        }
    }

    #[test]
    fn create_branch_works_from_branch_prompt_and_remote_checkout() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            ControllerPlugin,
            OperationChangesPlugin,
        ));

        let page = app
            .world_mut()
            .spawn((
                GitState {
                    snapshot: GitPageSnapshot {
                        workspace: "/tmp/repo".to_string(),
                        repository: Some(sample_repository()),
                        loading: false,
                        local_branches: GitCatalogProgress {
                            loaded: true,
                            ..Default::default()
                        },
                        remote_branches: GitCatalogProgress {
                            loaded: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                },
                GitPageControllerState {
                    focused_panel: GitPanel::Branches,
                    branch_collection: GitBranchCollection::Local,
                    selected_branch_collection: GitBranchCollection::Local,
                    selected_branch: "main".to_string(),
                    branch_prompt: Some(GitBranchPrompt::Create {
                        base: "main".to_string(),
                    }),
                    branch_draft: "feat/new-branch".to_string(),
                    ..Default::default()
                },
                PendingBranchCheckout::default(),
            ))
            .id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: GitBranchSubmitRequest,
        });
        app.update();

        let created: Vec<(String, String)> = app
            .world_mut()
            .query::<&CreateBranchJob>()
            .iter(app.world())
            .map(|job| (job.branch.clone(), job.start_point.clone()))
            .collect();
        assert_eq!(
            created,
            vec![("feat/new-branch".to_string(), "main".to_string())]
        );
        assert!(
            app.world()
                .get::<GitPageControllerState>(page)
                .unwrap()
                .branch_prompt
                .is_none()
        );

        let mut controller = app
            .world_mut()
            .get_mut::<GitPageControllerState>(page)
            .unwrap();
        controller.branch_collection = GitBranchCollection::Remote;
        controller.selected_branch_collection = GitBranchCollection::Remote;
        controller.selected_branch = "origin/topic".to_string();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: GitCreateBranchRequest {
                repo_root: "/tmp/repo".to_string(),
                branch: "topic".to_string(),
                start_point: "origin/topic".to_string(),
            },
        });
        app.update();

        let created: Vec<(String, String)> = app
            .world_mut()
            .query::<&CreateBranchJob>()
            .iter(app.world())
            .map(|job| (job.branch.clone(), job.start_point.clone()))
            .collect();
        assert!(created.contains(&("topic".to_string(), "origin/topic".to_string())));
    }
}
