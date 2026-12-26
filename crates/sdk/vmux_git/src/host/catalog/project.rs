use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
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

struct ApplyCatalogSnapshot<T> {
    entity: Entity,
    catalog: GitCatalog,
    snapshot: PagedListSnapshot<T>,
    into_entries: fn(Vec<T>) -> GitCatalogEntries,
}

impl<T: Send + 'static> Command for ApplyCatalogSnapshot<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut query = world.query::<(
            &mut GitState,
            &mut GitCatalogRevision,
            &mut CatalogSyncState,
        )>();
        let Ok((mut state, mut revision, mut sync_state)) = query.get_mut(world, self.entity)
        else {
            return;
        };
        if state.snapshot.repository.is_none() {
            return;
        }
        let current = state.snapshot.catalog(self.catalog);
        let loaded = self.snapshot.revision > 0 || !self.snapshot.items.is_empty();
        let progress = GitCatalogProgress {
            initialized: current.initialized || loaded,
            loaded,
            loading: self.snapshot.loading_more,
            has_more: self.snapshot.has_more,
            failed: self.snapshot.failed,
        };
        let slot = CatalogSlot::from(self.catalog).0;
        let revision_changed = self.snapshot.revision != sync_state.revisions[slot];
        let progress_changed = progress != current
            || progress.loading != sync_state.loading[slot]
            || progress.has_more != sync_state.has_more[slot]
            || progress.failed != sync_state.failed[slot];
        if !revision_changed && !progress_changed {
            return;
        }
        sync_state.revisions[slot] = self.snapshot.revision;
        sync_state.loading[slot] = progress.loading;
        sync_state.has_more[slot] = progress.has_more;
        sync_state.failed[slot] = progress.failed;
        sync_state.initialized[slot] = true;
        let entries = revision_changed.then(|| (self.into_entries)(self.snapshot.items));
        let message = if self.snapshot.failed {
            self.snapshot.error
        } else if current.failed && !state.snapshot.has_failed_catalog() {
            Some(String::new())
        } else {
            None
        };
        let patch = GitCatalogPatch {
            catalog: self.catalog,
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
        world.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
            self.entity,
            &patch,
        ));
    }
}

fn local_branches(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<LocalBranchesCatalog, GitCatalogKey, usize, Vec<GitBranchEntry>>,
    mut commands: Commands,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            commands.queue(ApplyCatalogSnapshot {
                entity,
                catalog: GitCatalog::LocalBranches,
                snapshot,
                into_entries: GitCatalogEntries::LocalBranches,
            });
        }
    }
}

fn remote_branches(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<RemoteBranchesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<RemoteBranchesCatalog, GitCatalogKey, usize, Vec<GitBranchEntry>>,
    mut commands: Commands,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            commands.queue(ApplyCatalogSnapshot {
                entity,
                catalog: GitCatalog::RemoteBranches,
                snapshot,
                into_entries: GitCatalogEntries::RemoteBranches,
            });
        }
    }
}

fn tags(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<TagsCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<TagsCatalog, GitCatalogKey, usize, Vec<GitTagEntry>>,
    mut commands: Commands,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            commands.queue(ApplyCatalogSnapshot {
                entity,
                catalog: GitCatalog::Tags,
                snapshot,
                into_entries: GitCatalogEntries::Tags,
            });
        }
    }
}

fn commits(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<CommitsCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<CommitsCatalog, GitCatalogKey, usize, Vec<GitCommitEntry>>,
    mut commands: Commands,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            commands.queue(ApplyCatalogSnapshot {
                entity,
                catalog: GitCatalog::Commits,
                snapshot,
                into_entries: GitCatalogEntries::Commits,
            });
        }
    }
}

fn stashes(
    subs: Query<(
        Entity,
        &InfiniteQuerySubscription<StashesCatalog, GitCatalogKey>,
    )>,
    client: InfiniteQueryClient<StashesCatalog, GitCatalogKey, usize, Vec<GitStashEntry>>,
    mut commands: Commands,
) {
    for (entity, sub) in &subs {
        if let Some(snapshot) = client.paged_snapshot(&sub.key) {
            commands.queue(ApplyCatalogSnapshot {
                entity,
                catalog: GitCatalog::Stashes,
                snapshot,
                into_entries: GitCatalogEntries::Stashes,
            });
        }
    }
}
