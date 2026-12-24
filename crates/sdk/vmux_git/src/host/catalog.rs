use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin};

use crate::event::{GitCatalog, GitCatalogNextRequest};
use crate::state::{GitCatalogPatch, GitPageControllerState, GitPanel, GitUiState};

use super::GitUpdateSet;
use super::controller::CommitObjectId;
use super::job::{CatalogJob, GitForegroundRead};
use super::job_runner::GitJob;
use super::repository::GitRepository;
use super::state::{CatalogRevisionStarted, GitCatalogRevision, GitState};

const CATALOG_PAGE_SIZE: usize = 40;
const AUTO_COMMIT_LIMIT: usize = 400;

pub(super) struct CatalogPlugin;

#[derive(Component, Clone, PartialEq, Eq)]
struct CatalogContext {
    panel: GitPanel,
    branch_collection: crate::state::GitBranchCollection,
    selected_commit: String,
}

impl From<&GitPageControllerState> for CatalogContext {
    fn from(controller: &GitPageControllerState) -> Self {
        Self {
            panel: controller.focused_panel,
            branch_collection: controller.branch_collection,
            selected_commit: controller.selected_commit.clone(),
        }
    }
}

struct CatalogQueueTarget<'a> {
    entity: Entity,
    repo_root: &'a str,
    current_branch: &'a str,
}

impl CatalogQueueTarget<'_> {
    fn requested_catalogs(
        controller: &GitPageControllerState,
        has_staged: bool,
    ) -> Vec<GitCatalog> {
        let mut catalogs = vec![GitCatalog::LocalBranches];
        if !controller.selected_commit.is_empty() || has_staged {
            catalogs.push(GitCatalog::Commits);
        }
        match controller.focused_panel {
            GitPanel::Branches => catalogs.push(controller.branch_collection.into()),
            GitPanel::Commits => catalogs.push(GitCatalog::Commits),
            GitPanel::Stash => catalogs.push(GitCatalog::Stashes),
            GitPanel::Files => {}
        }
        catalogs.dedup();
        catalogs
    }

    fn retry_failed(
        controller: &GitPageControllerState,
        state: &mut GitState,
        patches: &mut Vec<GitCatalogPatch>,
    ) {
        let mut retried = false;
        let mut retries = vec![GitCatalog::LocalBranches];
        match controller.focused_panel {
            GitPanel::Branches => retries.push(controller.branch_collection.into()),
            GitPanel::Commits => retries.push(GitCatalog::Commits),
            GitPanel::Stash => retries.push(GitCatalog::Stashes),
            GitPanel::Files => {}
        }
        retries.dedup();
        for catalog in retries {
            if !state.snapshot.catalog(catalog).failed {
                continue;
            }
            let progress = crate::state::GitCatalogProgress::default();
            *state.snapshot.catalog_mut(catalog) = progress;
            patches.push(GitCatalogPatch {
                catalog,
                offset: 0,
                entries: None,
                progress,
                message: None,
            });
            retried = true;
        }
        if retried && !state.snapshot.has_failed_catalog() {
            state.snapshot.message.clear();
            if let Some(patch) = patches.last_mut() {
                patch.message = Some(String::new());
            }
        }
    }

    fn queue_catalog(
        &self,
        catalog: GitCatalog,
        offset: usize,
        state: &mut GitState,
        revision: &mut GitCatalogRevision,
        patches: &mut Vec<GitCatalogPatch>,
    ) -> (GitJob, GitForegroundRead, GitRepository, CatalogJob) {
        let progress = crate::state::GitCatalogProgress {
            loading: true,
            ..state.snapshot.catalog(catalog)
        };
        *state.snapshot.catalog_mut(catalog) = progress;
        patches.push(GitCatalogPatch {
            catalog,
            offset: u32::try_from(offset).unwrap_or(u32::MAX),
            entries: None,
            progress,
            message: None,
        });
        let generation = CatalogRevisionStarted::from((revision, catalog)).0;
        (
            GitJob::new(self.entity),
            GitForegroundRead,
            GitRepository::at(self.repo_root.to_string()),
            CatalogJob {
                catalog,
                current_branch: self.current_branch.to_string(),
                offset,
                limit: CATALOG_PAGE_SIZE,
                revision: state.snapshot.nonce,
                generation,
            },
        )
    }
}

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<GitCatalogNextRequest>())
            .add_observer(load_next)
            .add_systems(Update, sync_catalogs.in_set(GitUpdateSet::Catalog));
    }
}

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
struct CatalogPage {
    entity: Entity,
    state: &'static mut GitState,
    controller: Ref<'static, GitPageControllerState>,
    revision: &'static mut GitCatalogRevision,
    context: Option<&'static CatalogContext>,
}

fn sync_catalogs(
    mut pages: Query<
        CatalogPage,
        Or<(
            Changed<GitState>,
            Changed<GitPageControllerState>,
            Changed<GitCatalogRevision>,
        )>,
    >,
    mut commands: Commands,
) {
    for mut page in &mut pages {
        let entity = page.entity;
        let controller = page.controller;
        let context = page.context;
        let mut patches = Vec::new();
        let (current_branch, repo_root, commit_offset, selected_commit_missing, has_staged) = {
            let Some(repository) = page.state.snapshot.repository.as_ref() else {
                continue;
            };
            (
                repository.branch.clone(),
                repository.repo_root.clone(),
                repository.commits.len(),
                !controller.selected_commit.is_empty()
                    && !repository
                        .commits
                        .iter()
                        .any(|entry| entry.sha == controller.selected_commit),
                repository.files.iter().any(|entry| entry.staged),
            )
        };
        let target = CatalogQueueTarget {
            entity,
            repo_root: &repo_root,
            current_branch: &current_branch,
        };
        let next_context = CatalogContext::from(&*controller);
        if context != Some(&next_context) {
            CatalogQueueTarget::retry_failed(
                &controller,
                page.state.bypass_change_detection(),
                &mut patches,
            );
            commands.entity(entity).insert(next_context);
        }
        let branch_files_pending = controller.focused_panel == GitPanel::Branches
            && !controller.selected_branch.is_empty()
            && page.state.snapshot.branch_files_error.is_empty()
            && page.state.snapshot.branch_files_reference != controller.selected_branch;
        if branch_files_pending {
            for patch in patches {
                commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                    entity, &patch,
                ));
            }
            continue;
        }
        let local_branches = page.state.snapshot.local_branches;
        if !local_branches.loaded && !local_branches.loading && !local_branches.failed {
            let job = target.queue_catalog(
                GitCatalog::LocalBranches,
                0,
                page.state.bypass_change_detection(),
                &mut page.revision,
                &mut patches,
            );
            commands.spawn(job);
        }
        let commits = page.state.snapshot.commits;
        if selected_commit_missing
            && CommitObjectId::from(controller.selected_commit.as_str()).0
            && commit_offset < AUTO_COMMIT_LIMIT
            && commits.loaded
            && commits.has_more
            && !commits.loading
            && !commits.failed
        {
            let job = target.queue_catalog(
                GitCatalog::Commits,
                commit_offset,
                page.state.bypass_change_detection(),
                &mut page.revision,
                &mut patches,
            );
            commands.spawn(job);
        }
        for catalog in CatalogQueueTarget::requested_catalogs(&controller, has_staged) {
            let progress = page.state.snapshot.catalog(catalog);
            if progress.loaded || progress.loading || progress.failed {
                continue;
            }
            let job = target.queue_catalog(
                catalog,
                0,
                page.state.bypass_change_detection(),
                &mut page.revision,
                &mut patches,
            );
            commands.spawn(job);
        }
        for patch in patches {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                entity, &patch,
            ));
        }
    }
}

fn load_next(
    trigger: On<UiEvent<GitCatalogNextRequest>>,
    mut pages: Query<(&mut GitState, &mut GitCatalogRevision)>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let catalog = trigger.event().payload.catalog;
    let Ok((mut state, mut revision)) = pages.get_mut(webview) else {
        return;
    };
    let progress = state.snapshot.catalog(catalog);
    if !progress.loaded || progress.loading || !progress.has_more {
        return;
    }
    let Some(repository) = state.snapshot.repository.as_ref() else {
        return;
    };
    let current_branch = repository.branch.clone();
    let repo_root = repository.repo_root.clone();
    let offset = repository.catalog_len(catalog);
    let progress = crate::state::GitCatalogProgress {
        loading: true,
        ..progress
    };
    *state
        .bypass_change_detection()
        .snapshot
        .catalog_mut(catalog) = progress;
    let patch = GitCatalogPatch {
        catalog,
        offset: u32::try_from(offset).unwrap_or(u32::MAX),
        entries: None,
        progress,
        message: None,
    };
    commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
        webview, &patch,
    ));
    let generation = CatalogRevisionStarted::from((&mut *revision, catalog)).0;
    commands.spawn((
        GitJob::new(webview),
        GitRepository::at(repo_root),
        CatalogJob {
            catalog,
            current_branch,
            offset,
            limit: CATALOG_PAGE_SIZE,
            revision: state.snapshot.nonce,
            generation,
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{GitCommitEntry, GitRepositorySnapshot};

    fn repository() -> GitRepositorySnapshot {
        GitRepositorySnapshot {
            path: "/tmp/repository".to_string(),
            repo_root: "/tmp/repository".to_string(),
            repo_name: "repository".to_string(),
            is_worktree: false,
            branch: "main".to_string(),
            base_ref: String::new(),
            upstream: String::new(),
            ahead: 0,
            behind: 0,
            files: Vec::new(),
            commits: Vec::new(),
            branches: Vec::new(),
            remote_branches: Vec::new(),
            tags: Vec::new(),
            stashes: Vec::new(),
        }
    }

    fn commit(index: usize) -> GitCommitEntry {
        let sha = format!("{index:040x}");
        GitCommitEntry {
            short_sha: sha.get(..7).unwrap_or(&sha).to_string(),
            sha,
            author: String::new(),
            date: String::new(),
            summary: String::new(),
            body: String::new(),
            references: String::new(),
        }
    }

    #[test]
    fn commit_message_edits_do_not_retry_failed_catalogs() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            CatalogPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((
                super::super::state::GitState {
                    snapshot: crate::state::GitPageSnapshot {
                        repository: Some(repository()),
                        local_branches: crate::state::GitCatalogProgress {
                            loaded: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                },
                GitPageControllerState {
                    focused_panel: GitPanel::Files,
                    ..Default::default()
                },
            ))
            .id();
        app.update();

        app.world_mut()
            .get_mut::<super::super::state::GitState>(page)
            .unwrap()
            .snapshot = crate::state::GitPageSnapshot {
            repository: Some(repository()),
            local_branches: crate::state::GitCatalogProgress {
                loaded: true,
                ..Default::default()
            },
            commits: crate::state::GitCatalogProgress {
                failed: true,
                ..Default::default()
            },
            message: "catalog failed".to_string(),
            ..Default::default()
        };
        app.world_mut()
            .get_mut::<GitPageControllerState>(page)
            .unwrap()
            .commit_message = "message".to_string();
        app.update();

        assert!(
            app.world()
                .get::<super::super::state::GitState>(page)
                .unwrap()
                .snapshot
                .commits
                .failed
        );
        assert_eq!(
            app.world()
                .get::<super::super::state::GitState>(page)
                .unwrap()
                .snapshot
                .message,
            "catalog failed"
        );

        app.world_mut()
            .get_mut::<GitPageControllerState>(page)
            .unwrap()
            .focused_panel = GitPanel::Commits;
        app.update();

        let progress = app
            .world()
            .get::<super::super::state::GitState>(page)
            .unwrap()
            .snapshot
            .commits;
        assert!(!progress.failed);
        assert!(progress.loading);
        assert!(
            app.world()
                .get::<super::super::state::GitState>(page)
                .unwrap()
                .snapshot
                .message
                .is_empty()
        );
    }

    #[test]
    fn automatic_commit_lookup_stops_at_the_bounded_limit() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            CatalogPlugin,
        ));
        let mut repository = repository();
        repository.commits = (0..AUTO_COMMIT_LIMIT).map(commit).collect();
        let controller = GitPageControllerState {
            selected_commit: "f".repeat(40),
            focused_panel: GitPanel::Commits,
            ..Default::default()
        };
        let page = app
            .world_mut()
            .spawn((
                super::super::state::GitState {
                    snapshot: crate::state::GitPageSnapshot {
                        repository: Some(repository),
                        local_branches: crate::state::GitCatalogProgress {
                            loaded: true,
                            ..Default::default()
                        },
                        commits: crate::state::GitCatalogProgress {
                            loaded: true,
                            has_more: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                },
                controller.clone(),
                CatalogContext::from(&controller),
            ))
            .id();

        app.update();

        let state = app
            .world()
            .get::<super::super::state::GitState>(page)
            .unwrap();
        assert!(!state.snapshot.commits.loading);
        let mut jobs = app.world_mut().query::<&CatalogJob>();
        assert_eq!(jobs.iter(app.world()).count(), 0);
    }

    #[test]
    fn catalog_revision_continues_automatic_commit_lookup() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            CatalogPlugin,
        ));
        let mut repository = repository();
        repository.commits.push(commit(0));
        let controller = GitPageControllerState {
            selected_commit: "f".repeat(40),
            focused_panel: GitPanel::Commits,
            ..Default::default()
        };
        let page = app
            .world_mut()
            .spawn((
                super::super::state::GitState {
                    snapshot: crate::state::GitPageSnapshot {
                        repository: Some(repository),
                        local_branches: crate::state::GitCatalogProgress {
                            loaded: true,
                            ..Default::default()
                        },
                        commits: crate::state::GitCatalogProgress {
                            loaded: true,
                            loading: true,
                            has_more: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                },
                controller.clone(),
                CatalogContext::from(&controller),
            ))
            .id();
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&CatalogJob>()
                .iter(app.world())
                .count(),
            0
        );

        app.world_mut()
            .get_mut::<super::super::state::GitState>(page)
            .unwrap()
            .bypass_change_detection()
            .snapshot
            .commits
            .loading = false;
        let mut revision = app.world_mut().get_mut::<GitCatalogRevision>(page).unwrap();
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        app.update();

        let jobs = app
            .world_mut()
            .query::<&CatalogJob>()
            .iter(app.world())
            .map(|job| (job.catalog, job.offset))
            .collect::<Vec<_>>();
        assert_eq!(jobs, [(GitCatalog::Commits, 1)]);
    }

    #[test]
    fn branch_files_load_before_branch_catalogs() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            CatalogPlugin,
        ));
        let controller = GitPageControllerState {
            selected_branch: "feature".to_string(),
            focused_panel: GitPanel::Branches,
            ..Default::default()
        };
        let page = app
            .world_mut()
            .spawn((
                super::super::state::GitState {
                    snapshot: crate::state::GitPageSnapshot {
                        repository: Some(repository()),
                        ..Default::default()
                    },
                },
                controller.clone(),
                CatalogContext::from(&controller),
            ))
            .id();

        app.update();

        let mut jobs = app.world_mut().query::<&CatalogJob>();
        assert_eq!(jobs.iter(app.world()).count(), 0);

        let patch = crate::state::GitBranchFilesPatch {
            reference: "feature".to_string(),
            base_ref: Some("main".to_string()),
            diff_paths: Some(Vec::new()),
            page: None,
            diff_loading: Some(false),
            loading: false,
            error: String::new(),
        };
        app.world_mut()
            .get_mut::<super::super::state::GitState>(page)
            .unwrap()
            .bypass_change_detection()
            .snapshot
            .apply_branch_files_patch(&patch);
        let mut revision = app.world_mut().get_mut::<GitCatalogRevision>(page).unwrap();
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        app.update();

        let mut query = app
            .world_mut()
            .query_filtered::<&CatalogJob, With<GitForegroundRead>>();
        let jobs = query
            .iter(app.world())
            .map(|job| job.catalog)
            .collect::<Vec<_>>();
        assert_eq!(jobs, [GitCatalog::LocalBranches]);
    }
}
