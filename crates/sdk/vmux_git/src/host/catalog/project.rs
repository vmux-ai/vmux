use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_query::{InfiniteQueryClient, InfiniteQuerySubscription, PagedListSnapshot, QuerySet};

use crate::event::{GitBranchEntry, GitCatalog, GitCommitEntry, GitStashEntry, GitTagEntry};
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{GitCatalogEntries, GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::{
    CatalogSlot, CatalogSyncState, CommitsCatalog, GitCatalogKey, LocalBranchesCatalog,
    RemoteBranchesCatalog, StashesCatalog, TagsCatalog,
};

pub(super) struct CatalogProjectionPlugin;

impl Plugin for CatalogProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (local_branches, remote_branches, tags, commits, stashes).in_set(QuerySet::Reconcile),
        );
    }
}

#[derive(SystemParam)]
struct CatalogProjector<'w, 's> {
    pages: Query<
        'w,
        's,
        (
            &'static mut GitState,
            &'static mut GitCatalogRevision,
            &'static mut CatalogSyncState,
        ),
    >,
    commands: Commands<'w, 's>,
}

impl CatalogProjector<'_, '_> {
    fn apply<T>(
        &mut self,
        entity: Entity,
        catalog: GitCatalog,
        snapshot: PagedListSnapshot<T>,
        into_entries: fn(Vec<T>) -> GitCatalogEntries,
    ) {
        let Ok((mut state, mut revision, mut sync_state)) = self.pages.get_mut(entity) else {
            return;
        };
        if state.snapshot.repository.is_none() {
            return;
        }
        let current = state.snapshot.catalog(catalog);
        let loaded = snapshot.revision > 0 || !snapshot.items.is_empty();
        let progress = GitCatalogProgress {
            initialized: current.initialized || loaded,
            loaded,
            loading: snapshot.loading_more,
            has_more: snapshot.has_more,
            failed: snapshot.failed,
        };
        let slot = CatalogSlot::from(catalog).0;
        let revision_changed = snapshot.revision != sync_state.revisions[slot];
        let progress_changed = progress != current
            || progress.loading != sync_state.loading[slot]
            || progress.has_more != sync_state.has_more[slot]
            || progress.failed != sync_state.failed[slot];
        if !revision_changed && !progress_changed {
            return;
        }
        sync_state.revisions[slot] = snapshot.revision;
        sync_state.loading[slot] = progress.loading;
        sync_state.has_more[slot] = progress.has_more;
        sync_state.failed[slot] = progress.failed;
        sync_state.initialized[slot] = true;
        let entries = revision_changed.then(|| into_entries(snapshot.items));
        let message = if snapshot.failed {
            snapshot.error
        } else if current.failed && !state.snapshot.has_failed_catalog() {
            Some(String::new())
        } else {
            None
        };
        let patch = GitCatalogPatch {
            catalog,
            offset: 0,
            entries,
            progress,
            message,
        };
        state
            .bypass_change_detection()
            .snapshot
            .apply_catalog_patch(&patch);
        if !progress.failed && !state.snapshot.has_failed_catalog() && current.failed {
            state.bypass_change_detection().snapshot.message.clear();
        }
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        self.commands
            .trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity, &patch,
            ));
    }
}

fn local_branches(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<LocalBranchesCatalog, GitCatalogKey, usize, Vec<GitBranchEntry>>,
    mut projector: CatalogProjector,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            projector.apply(
                entity,
                GitCatalog::LocalBranches,
                snapshot,
                GitCatalogEntries::LocalBranches,
            );
        }
    }
}

fn remote_branches(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<RemoteBranchesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<RemoteBranchesCatalog, GitCatalogKey, usize, Vec<GitBranchEntry>>,
    mut projector: CatalogProjector,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            projector.apply(
                entity,
                GitCatalog::RemoteBranches,
                snapshot,
                GitCatalogEntries::RemoteBranches,
            );
        }
    }
}

fn tags(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<TagsCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<TagsCatalog, GitCatalogKey, usize, Vec<GitTagEntry>>,
    mut projector: CatalogProjector,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            projector.apply(entity, GitCatalog::Tags, snapshot, GitCatalogEntries::Tags);
        }
    }
}

fn commits(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<CommitsCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<CommitsCatalog, GitCatalogKey, usize, Vec<GitCommitEntry>>,
    mut projector: CatalogProjector,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            projector.apply(
                entity,
                GitCatalog::Commits,
                snapshot,
                GitCatalogEntries::Commits,
            );
        }
    }
}

fn stashes(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<StashesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<StashesCatalog, GitCatalogKey, usize, Vec<GitStashEntry>>,
    mut projector: CatalogProjector,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            projector.apply(
                entity,
                GitCatalog::Stashes,
                snapshot,
                GitCatalogEntries::Stashes,
            );
        }
    }
}
