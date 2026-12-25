use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use vmux_query::{InfiniteQuerySubscription, QuerySet};

use crate::event::GitCatalog;
use crate::host::GitUpdateSet;
use crate::host::controller::CommitObjectId;
use crate::host::state::{GitCatalogRevision, GitState};
use crate::state::{
    GitCatalogPatch, GitCatalogProgress, GitPageControllerState, GitPanel, GitUiState,
};

use super::fetch::{CATALOG_POLICY, COMMIT_MAX_PAGES};
use super::requests::{CatalogNextWriters, CatalogRetryWriters};
use super::{
    CatalogContext, CatalogSlot, CatalogSyncState, CommitsCatalog, GitCatalogKey,
    LocalBranchesCatalog, RemoteBranchesCatalog, StashesCatalog, TagsCatalog,
};

pub(super) const AUTO_COMMIT_LIMIT: usize = 400;

const ALL_CATALOGS: [GitCatalog; 5] = [
    GitCatalog::LocalBranches,
    GitCatalog::RemoteBranches,
    GitCatalog::Tags,
    GitCatalog::Commits,
    GitCatalog::Stashes,
];

pub(super) struct CatalogSyncPlugin;

impl Plugin for CatalogSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retry_focused, bevy_ecs::schedule::ApplyDeferred, reconcile)
                .chain()
                .in_set(GitUpdateSet::Catalog)
                .before(QuerySet::Invalidate),
        );
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct CatalogPage {
    entity: Entity,
    state: &'static mut GitState,
    controller: Ref<'static, GitPageControllerState>,
    sync_state: &'static mut CatalogSyncState,
    context: Option<&'static CatalogContext>,
    local_sub: Option<&'static InfiniteQuerySubscription<LocalBranchesCatalog, GitCatalogKey>>,
    remote_sub: Option<&'static InfiniteQuerySubscription<RemoteBranchesCatalog, GitCatalogKey>>,
    tags_sub: Option<&'static InfiniteQuerySubscription<TagsCatalog, GitCatalogKey>>,
    commits_sub: Option<&'static InfiniteQuerySubscription<CommitsCatalog, GitCatalogKey>>,
    stashes_sub: Option<&'static InfiniteQuerySubscription<StashesCatalog, GitCatalogKey>>,
}

struct SubKeyLookup<'a>(Option<&'a GitCatalogKey>);

impl<'w> From<(&CatalogPageItem<'w, '_>, GitCatalog)> for SubKeyLookup<'w> {
    fn from((page, catalog): (&CatalogPageItem<'w, '_>, GitCatalog)) -> Self {
        Self(match catalog {
            GitCatalog::LocalBranches => page.local_sub.map(|sub| &sub.key),
            GitCatalog::RemoteBranches => page.remote_sub.map(|sub| &sub.key),
            GitCatalog::Tags => page.tags_sub.map(|sub| &sub.key),
            GitCatalog::Commits => page.commits_sub.map(|sub| &sub.key),
            GitCatalog::Stashes => page.stashes_sub.map(|sub| &sub.key),
        })
    }
}

impl
    From<(
        &mut CatalogSyncState,
        GitCatalog,
        &str,
        &str,
        GitCatalogProgress,
    )> for GitCatalogKey
{
    fn from(
        (sync_state, catalog, repo_root, branch, progress): (
            &mut CatalogSyncState,
            GitCatalog,
            &str,
            &str,
            GitCatalogProgress,
        ),
    ) -> Self {
        let slot = CatalogSlot::from(catalog).0;
        let source_changed = sync_state.repo_root != repo_root || sync_state.branch != branch;
        if source_changed {
            sync_state.repo_root.clear();
            sync_state.repo_root.push_str(repo_root);
            sync_state.branch.clear();
            sync_state.branch.push_str(branch);
            for index in 0..5 {
                sync_state.epochs[index] = sync_state.epochs[index].wrapping_add(1).max(1);
                sync_state.revisions[index] = 0;
                sync_state.loading[index] = false;
                sync_state.has_more[index] = false;
                sync_state.failed[index] = false;
                sync_state.initialized[index] = false;
            }
        } else {
            let refreshed = sync_state.initialized[slot]
                && !progress.loaded
                && !progress.loading
                && !progress.failed;
            if refreshed || sync_state.epochs[slot] == 0 {
                sync_state.epochs[slot] = sync_state.epochs[slot].wrapping_add(1).max(1);
                sync_state.revisions[slot] = 0;
                sync_state.loading[slot] = false;
                sync_state.has_more[slot] = false;
                sync_state.failed[slot] = false;
                sync_state.initialized[slot] = false;
            }
        }
        Self {
            repo_root: PathBuf::from(repo_root),
            current_branch: branch.to_string(),
            epoch: sync_state.epochs[slot],
        }
    }
}

type Sub<Q> = InfiniteQuerySubscription<Q, GitCatalogKey>;

#[derive(SystemParam)]
struct CatalogSynchronizer<'w, 's> {
    next_writers: CatalogNextWriters<'w>,
    commands: Commands<'w, 's>,
}

impl CatalogSynchronizer<'_, '_> {
    fn insert_typed<Q: Send + Sync + 'static>(
        &mut self,
        entity: Entity,
        key: GitCatalogKey,
        max_pages: Option<usize>,
    ) {
        let tag = key.repo_root.to_string_lossy().into_owned();
        self.commands.entity(entity).insert(Sub::<Q> {
            key,
            force: false,
            policy: Some(CATALOG_POLICY),
            max_pages,
            tags: vec![tag],
            marker: PhantomData,
        });
    }

    fn insert_sub(&mut self, entity: Entity, catalog: GitCatalog, key: GitCatalogKey) {
        match catalog {
            GitCatalog::LocalBranches => {
                self.insert_typed::<LocalBranchesCatalog>(entity, key, None)
            }
            GitCatalog::RemoteBranches => {
                self.insert_typed::<RemoteBranchesCatalog>(entity, key, None)
            }
            GitCatalog::Tags => self.insert_typed::<TagsCatalog>(entity, key, None),
            GitCatalog::Commits => {
                self.insert_typed::<CommitsCatalog>(entity, key, Some(COMMIT_MAX_PAGES))
            }
            GitCatalog::Stashes => self.insert_typed::<StashesCatalog>(entity, key, None),
        }
    }

    fn remove_sub(&mut self, entity: Entity, catalog: GitCatalog) {
        let mut target = self.commands.entity(entity);
        match catalog {
            GitCatalog::LocalBranches => target.remove::<Sub<LocalBranchesCatalog>>(),
            GitCatalog::RemoteBranches => target.remove::<Sub<RemoteBranchesCatalog>>(),
            GitCatalog::Tags => target.remove::<Sub<TagsCatalog>>(),
            GitCatalog::Commits => target.remove::<Sub<CommitsCatalog>>(),
            GitCatalog::Stashes => target.remove::<Sub<StashesCatalog>>(),
        };
    }

    fn sync_subscriptions(
        &mut self,
        page: &mut CatalogPageItem<'_, '_>,
        requested: &[GitCatalog],
        repo_root: &str,
        branch: &str,
        patches: &mut Vec<GitCatalogPatch>,
    ) {
        let entity = page.entity;
        for catalog in ALL_CATALOGS {
            if !requested.contains(&catalog) && SubKeyLookup::from((&*page, catalog)).0.is_some() {
                self.remove_sub(entity, catalog);
            }
        }
        for &catalog in requested {
            let progress = page.state.snapshot.catalog(catalog);
            let desired_key =
                GitCatalogKey::from((&mut *page.sync_state, catalog, repo_root, branch, progress));
            let existing_key = SubKeyLookup::from((&*page, catalog)).0.cloned();
            if !progress.loaded && !progress.loading && !progress.failed {
                let next_progress = GitCatalogProgress {
                    loading: true,
                    ..progress
                };
                *page
                    .state
                    .bypass_change_detection()
                    .snapshot
                    .catalog_mut(catalog) = next_progress;
                let slot = CatalogSlot::from(catalog).0;
                page.sync_state.initialized[slot] = true;
                page.sync_state.loading[slot] = true;
                patches.push(GitCatalogPatch {
                    catalog,
                    offset: 0,
                    entries: None,
                    progress: next_progress,
                    message: None,
                });
                self.insert_sub(entity, catalog, desired_key);
            } else if existing_key.as_ref().is_some_and(|key| key != &desired_key) {
                self.insert_sub(entity, catalog, desired_key);
            }
        }
    }
}

fn retry_focused(
    mut pages: Query<
        CatalogPage,
        Or<(
            Changed<GitState>,
            Changed<GitPageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut retry_writers: CatalogRetryWriters,
    mut commands: Commands,
) {
    for mut page in &mut pages {
        if page.state.snapshot.repository.is_none() {
            continue;
        }
        let next_context = CatalogContext::from(&*page.controller);
        if page.context == Some(&next_context) {
            continue;
        }
        let entity = page.entity;
        let mut catalogs = vec![GitCatalog::LocalBranches];
        match page.controller.focused_panel {
            GitPanel::Branches => catalogs.push(page.controller.branch_collection.into()),
            GitPanel::Commits => catalogs.push(GitCatalog::Commits),
            GitPanel::Stash => catalogs.push(GitCatalog::Stashes),
            GitPanel::Files => {}
        }
        catalogs.dedup();
        let mut patches = Vec::new();
        let mut retried = false;
        for catalog in catalogs {
            let current = page.state.snapshot.catalog(catalog);
            if !current.failed {
                continue;
            }
            let existing = SubKeyLookup::from((&page, catalog)).0.cloned();
            let progress = GitCatalogProgress {
                initialized: current.initialized,
                loaded: current.loaded,
                loading: existing.is_some(),
                has_more: current.has_more,
                failed: false,
            };
            *page
                .state
                .bypass_change_detection()
                .snapshot
                .catalog_mut(catalog) = progress;
            if let Some(key) = existing {
                let slot = CatalogSlot::from(catalog).0;
                page.sync_state.loading[slot] = true;
                page.sync_state.failed[slot] = false;
                retry_writers.write(catalog, key);
            }
            patches.push(GitCatalogPatch {
                catalog,
                offset: 0,
                entries: None,
                progress,
                message: None,
            });
            retried = true;
        }
        if retried && !page.state.snapshot.has_failed_catalog() {
            page.state
                .bypass_change_detection()
                .snapshot
                .message
                .clear();
            if let Some(patch) = patches.last_mut() {
                patch.message = Some(String::new());
            }
        }
        commands.entity(entity).insert(next_context);
        for patch in patches {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity, &patch,
            ));
        }
    }
}

fn reconcile(
    mut pages: Query<
        CatalogPage,
        Or<(
            Changed<GitState>,
            Changed<GitPageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut sync: CatalogSynchronizer,
) {
    for mut page in &mut pages {
        let entity = page.entity;
        let (current_branch, repo_root, commit_offset, selected_commit_missing, has_staged) = {
            let Some(repository) = page.state.snapshot.repository.as_ref() else {
                for catalog in ALL_CATALOGS {
                    if SubKeyLookup::from((&page, catalog)).0.is_some() {
                        sync.remove_sub(entity, catalog);
                    }
                }
                continue;
            };
            (
                repository.branch.clone(),
                repository.repo_root.clone(),
                repository.commits.len(),
                !page.controller.selected_commit.is_empty()
                    && !repository
                        .commits
                        .iter()
                        .any(|entry| entry.sha == page.controller.selected_commit),
                repository.files.iter().any(|entry| entry.staged),
            )
        };
        let branch_files_pending = page.controller.focused_panel == GitPanel::Branches
            && !page.controller.selected_branch.is_empty()
            && page.state.snapshot.branch_files_error.is_empty()
            && page.state.snapshot.branch_files_reference != page.controller.selected_branch;
        if branch_files_pending {
            continue;
        }
        let mut requested = vec![GitCatalog::LocalBranches];
        if !page.controller.selected_commit.is_empty() || has_staged {
            requested.push(GitCatalog::Commits);
        }
        match page.controller.focused_panel {
            GitPanel::Branches => requested.push(page.controller.branch_collection.into()),
            GitPanel::Commits => requested.push(GitCatalog::Commits),
            GitPanel::Stash => requested.push(GitCatalog::Stashes),
            GitPanel::Files => {}
        }
        requested.dedup();
        let mut patches = Vec::new();
        sync.sync_subscriptions(
            &mut page,
            &requested,
            &repo_root,
            &current_branch,
            &mut patches,
        );
        let commits = page.state.snapshot.commits;
        if selected_commit_missing
            && CommitObjectId::from(page.controller.selected_commit.as_str()).0
            && commit_offset < AUTO_COMMIT_LIMIT
            && commits.loaded
            && commits.has_more
            && !commits.loading
            && !commits.failed
            && let Some(key) = SubKeyLookup::from((&page, GitCatalog::Commits)).0.cloned()
        {
            let next_progress = GitCatalogProgress {
                loading: true,
                ..commits
            };
            page.state.bypass_change_detection().snapshot.commits = next_progress;
            page.sync_state.loading[CatalogSlot::from(GitCatalog::Commits).0] = true;
            patches.push(GitCatalogPatch {
                catalog: GitCatalog::Commits,
                offset: u32::try_from(commit_offset).unwrap_or(u32::MAX),
                entries: None,
                progress: next_progress,
                message: None,
            });
            sync.next_writers.write(GitCatalog::Commits, key);
        }
        for patch in patches {
            sync.commands
                .trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                    entity, &patch,
                ));
        }
    }
}
