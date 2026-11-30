use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiIpcEventPlugin, UiIpcInput};

use crate::event::{
    GitAmendRequest, GitCheckoutCommitRequest, GitCherryPickRequest, GitCreateBranchRequest,
    GitDeleteBranchRequest, GitFastForwardRequest, GitMergeRequest, GitOperationRequests,
    GitRebaseRequest, GitRevertRequest, GitStashDropRequest, GitStashPopRequest,
    GitStashPushRequest,
};
use crate::state::GitBranchPrompt;

use super::super::controller::PendingBranchCheckout;
use super::super::job::{
    AmendJob, CheckoutCommitJob, CherryPickJob, CreateBranchJob, DeleteBranchJob, FastForwardJob,
    MergeJob, RebaseJob, RevertJob, StashDropJob, StashPopJob, StashPushJob,
};
use super::super::job_runner::GitJob;
use super::super::repository::GitRepository;
use super::MutationAuthority;

pub(super) struct OperationChangesPlugin;

impl Plugin for OperationChangesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<GitOperationRequests>::default())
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
    trigger: On<UiIpcInput<GitAmendRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository().filter(|_| controller.operations.amend) else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        AmendJob,
    ));
}

fn checkout_commit_request(
    trigger: On<UiIpcInput<GitCheckoutCommitRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitCherryPickRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitCreateBranchRequest>>,
    authority: MutationAuthority,
    mut pending: Query<&mut PendingBranchCheckout>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
        return;
    };
    let base = match controller.branch_prompt.as_ref() {
        Some(GitBranchPrompt::Create { base }) => base,
        _ => return,
    };
    if !controller.operations.create_branch || base != &request.start_point {
        return;
    }
    if let Ok(mut pending) = pending.get_mut(entity) {
        pending.0.clone_from(&request.branch);
    }
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        CreateBranchJob {
            branch: request.branch.clone(),
            start_point: request.start_point.clone(),
        },
    ));
}

fn delete_branch_request(
    trigger: On<UiIpcInput<GitDeleteBranchRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitFastForwardRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitMergeRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitRebaseRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitRevertRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitStashDropRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitStashPopRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository() else {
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
    trigger: On<UiIpcInput<GitStashPushRequest>>,
    authority: MutationAuthority,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Some((state, controller)) = authority.page(entity) else {
        return;
    };
    let Some(repository) = state.repository().filter(|_| controller.operations.stash) else {
        return;
    };
    commands.spawn((
        GitJob::new(entity),
        GitRepository::at(repository.repo_root.clone()),
        StashPushJob,
    ));
}
