use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::page_location::{PageLocationUiState, PageLocationUrl};

use crate::event::FileStatus;
use crate::state::{
    BranchCheckout, BranchCollection, OperationEligibility, PageControllerState, Panel,
};

use super::super::state::{GitCatalogRevision, GitRepositoryRevision, GitState};
use super::{ControllerSet, GitCommitResultSequence, GitPageController, LocationCursor};

pub(super) struct ReconcilePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ReconcilePhase {
    State,
    Settle,
}

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset_location)
            .configure_sets(
                Update,
                (ReconcilePhase::State, ReconcilePhase::Settle)
                    .chain()
                    .in_set(ControllerSet::Reconcile),
            )
            .add_systems(
                Update,
                (reconcile, apply_location, select_default)
                    .chain()
                    .in_set(ReconcilePhase::State),
            )
            .add_systems(
                Update,
                (settle_commit, sync_url)
                    .chain()
                    .in_set(ReconcilePhase::Settle),
            )
            .add_systems(Update, operations.in_set(ControllerSet::Operations));
    }
}

fn apply_location(
    mut pages: Query<(
        &vmux_ecs::PageMetadata,
        &GitState,
        &mut LocationCursor,
        &mut PageControllerState,
    )>,
) {
    for (metadata, state, mut cursor, mut controller) in &mut pages {
        let fragment = metadata
            .url
            .split_once('#')
            .map(|(_, fragment)| fragment)
            .unwrap_or_default();
        if cursor.applied
            && cursor.fragment == fragment
            && cursor.document == metadata.url.split('#').next().unwrap_or(&metadata.url)
            && cursor.branch == controller.selected_branch
        {
            continue;
        }
        let _ = super::AppliedLocation::from((
            &mut *cursor,
            metadata.url.as_str(),
            state,
            &mut *controller,
        ));
    }
}

fn reset_location(event: On<Add<GitState>>, mut commands: Commands) {
    commands
        .entity(event.event_target())
        .insert(LocationCursor::default());
}

fn reconcile(
    mut pages: Query<
        (
            &GitState,
            Ref<GitRepositoryRevision>,
            &mut PageControllerState,
        ),
        Or<(Changed<GitState>, Changed<GitRepositoryRevision>)>,
    >,
) {
    for (state, _, mut controller) in &mut pages {
        let Some(repository) = state.snapshot.repository.as_ref() else {
            continue;
        };
        let mut next = controller.clone();
        let next_file = repository
            .files
            .iter()
            .find(|entry| entry.path_bytes == next.selected_path_bytes)
            .or_else(|| repository.files.first());
        next.selected_abs_path = next_file
            .map(|entry| {
                Path::new(&repository.repo_root)
                    .join(&entry.path)
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_default();
        next.selected_path = next_file
            .map(|entry| entry.path.clone())
            .unwrap_or_default();
        next.selected_path_bytes = next_file
            .map(|entry| entry.path_bytes.clone())
            .unwrap_or_default();
        if state.snapshot.commits.loaded
            && !state.snapshot.commits.has_more
            && !super::CommitObjectId::from(next.selected_commit.as_str()).0
            && !repository
                .commits
                .iter()
                .any(|entry| entry.sha == next.selected_commit)
        {
            next.selected_commit.clear();
        }
        let _ = super::ReconciledBranchSelection::from((&mut next, repository, &state.snapshot));
        if state.snapshot.stashes.loaded {
            next.selected_stash = repository
                .stashes
                .iter()
                .find(|entry| entry.reference == next.selected_stash)
                .or_else(|| repository.stashes.first())
                .map(|entry| entry.reference.clone())
                .unwrap_or_default();
        }
        if !repository.files.iter().any(|entry| {
            entry.path_bytes == next.confirm_discard
                && entry.unstaged
                && entry.status != FileStatus::Untracked
        }) {
            next.confirm_discard.clear();
        }
        if *controller != next {
            *controller = next;
        }
    }
}

fn select_default(
    mut pages: Query<
        GitPageController,
        Or<(
            Changed<GitState>,
            Changed<GitRepositoryRevision>,
            Changed<GitCatalogRevision>,
            Changed<PageControllerState>,
        )>,
    >,
) {
    for mut page in &mut pages {
        if page.state.snapshot.loading || !page.state.snapshot.commits.loaded {
            continue;
        }
        if page.controller.focused_panel != Panel::Commits
            || !page.controller.selected_commit.is_empty()
        {
            continue;
        }
        let Some(repository) = page.state.snapshot.repository.as_ref() else {
            continue;
        };
        let Some(commit) = repository.commits.first() else {
            continue;
        };
        page.controller.selected_commit.clone_from(&commit.sha);
    }
}

fn settle_commit(
    mut pages: Query<
        (
            &GitState,
            &mut PageControllerState,
            &mut GitCommitResultSequence,
        ),
        Changed<GitState>,
    >,
) {
    for (state, mut controller, mut handled) in &mut pages {
        let sequence = state.snapshot.result_sequence;
        if sequence == 0 || sequence == handled.0 {
            continue;
        }
        handled.0 = sequence;
        let Some(result) = state.snapshot.result.as_ref() else {
            continue;
        };
        if result.operation != "commit" {
            continue;
        }
        if result.ok && controller.commit_message.trim() == controller.commit_pending {
            controller.commit_message.clear();
        }
        controller.commit_pending.clear();
    }
}

fn operations(
    mut pages: Query<
        (
            &GitState,
            Ref<GitRepositoryRevision>,
            &mut PageControllerState,
        ),
        Or<(
            Changed<GitState>,
            Changed<GitRepositoryRevision>,
            Changed<PageControllerState>,
        )>,
    >,
) {
    for (state, _, mut controller) in &mut pages {
        if state.snapshot.loading {
            if controller.operations != OperationEligibility::default() {
                controller.operations = OperationEligibility::default();
            }
            continue;
        }
        let Some(repository) = state.snapshot.repository.as_ref() else {
            if controller.operations != OperationEligibility::default() {
                controller.operations = OperationEligibility::default();
            }
            continue;
        };
        let file = repository
            .files
            .iter()
            .find(|entry| entry.path_bytes == controller.selected_path_bytes);
        let branch = if controller.selected_branch_collection == BranchCollection::Local
            && state.snapshot.local_branches.loaded
        {
            repository
                .branches
                .iter()
                .find(|branch| branch.name == controller.selected_branch)
        } else {
            None
        };
        let commit = state.snapshot.commits.loaded
            && repository
                .commits
                .iter()
                .any(|entry| entry.sha == controller.selected_commit);
        let stash = state.snapshot.stashes.loaded
            && repository
                .stashes
                .iter()
                .any(|entry| entry.reference == controller.selected_stash);
        let staged = repository.files.iter().any(|entry| entry.staged);
        let branch_checkout = BranchCheckout::try_from((
            repository,
            controller.selected_branch_collection,
            controller.selected_branch.as_str(),
        ))
        .ok();
        let branch_selected = branch.is_some();
        let branch_mutable = branch.is_some_and(|branch| !branch.current);
        let next = OperationEligibility {
            stage_all: true,
            stash: !repository.files.is_empty(),
            amend: staged && !repository.commits.is_empty(),
            toggle_stage: file.is_some_and(|entry| entry.staged || entry.unstaged),
            discard: file
                .is_some_and(|entry| entry.unstaged && entry.status != FileStatus::Untracked),
            commit: staged,
            push: !repository.branch.is_empty(),
            checkout_branch: branch_checkout.is_some(),
            branch_checkout,
            create_branch: branch_selected,
            delete_branch: branch
                .is_some_and(|branch| !branch.current && branch.checkout.is_empty()),
            rebase: branch_mutable,
            merge: branch_mutable,
            fast_forward: branch_mutable,
            checkout_commit: commit,
            cherry_pick: commit,
            revert_commit: commit,
            stash_pop: stash,
            stash_drop: stash,
        };
        if controller.operations != next {
            controller.operations = next;
        }
    }
}

fn sync_url(
    mut pages: Query<
        (&GitState, &PageControllerState, &mut vmux_ecs::PageMetadata),
        Changed<PageControllerState>,
    >,
    routes: Query<&crate::RouteCodec>,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
    for (state, controller, mut page) in &mut pages {
        if !crate::RouteMatch::from((routes, page.url.as_str())).0 {
            continue;
        }
        let Some(repository) = state.snapshot.repository.as_ref() else {
            continue;
        };
        let selection = match controller.focused_panel {
            Panel::Branches => Some(controller.selected_branch.as_str()),
            Panel::Commits => Some(controller.selected_commit.as_str()),
            Panel::Stash => Some(controller.selected_stash.as_str()),
            Panel::Files => None,
        };
        let Some(url) = crate::BuiltRoute::from((
            routes,
            Path::new(&repository.repo_root),
            controller.focused_panel,
            selection,
        ))
        .0
        else {
            continue;
        };
        let location = PageLocationUiState::from(page.url.as_str());
        let url = PageLocationUrl::from((&location, url.as_str())).0;
        if page.url != url {
            page.url = url;
        }
    }
}
