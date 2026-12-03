use std::sync::Arc;
use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Operation;
use vmux_job::{JobPlugin as VmuxJobPlugin, JobRequest, JobResult};
use vmux_path::PathIdentity;

use crate::event::{GitCatalog, GitOperationError};
use crate::state::{GitCatalogEntries, GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::super::job::CatalogJob;
use super::super::read::SourceIdentity;
use super::super::repository::{GitCatalogPage, GitCatalogSnapshot, GitRepository};
use super::super::state::{GitCatalogRevision, GitState};
use super::start::PendingGitJobs;
use super::work::{CatalogPageExec, CatalogSnapshotExec};
use super::{FailureOutput, GitJob, GitJobRetired, GitJobRunning, JobPhaseSet};

pub(super) struct CatalogRunnerPlugin;

impl Plugin for CatalogRunnerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(VmuxJobPlugin::<(CatalogPageExec, CatalogSnapshotExec)>::default())
            .add_systems(PostUpdate, evict_snapshots)
            .add_systems(
                Update,
                (apply_page_results, apply_snapshot_results).in_set(JobPhaseSet::Poll),
            )
            .add_systems(
                Update,
                (materialize_snapshots, deliver_outputs)
                    .chain()
                    .in_set(JobPhaseSet::Deliver),
            )
            .add_systems(Update, start_jobs.in_set(JobPhaseSet::Start));
    }
}

#[derive(Component)]
struct CatalogSnapshot {
    owner: Entity,
    source: SourceIdentity,
    catalog: GitCatalog,
    branch: String,
    revision: u32,
    snapshot: Arc<GitCatalogSnapshot>,
    touched: Instant,
}

impl CatalogSnapshot {
    const CAPACITY: usize = 128;

    fn matches(&self, owner: Entity, repository: &GitRepository, job: &CatalogJob) -> bool {
        self.owner == owner
            && self.source.matches(repository.path())
            && self.catalog == job.catalog
            && self.branch == job.current_branch
            && self.revision == job.revision
    }
}

#[derive(Component)]
struct CatalogReadSource(SourceIdentity);

#[derive(Component)]
pub(super) struct CatalogSnapshotOutput(
    pub(super) Result<Arc<GitCatalogSnapshot>, GitOperationError>,
);

#[derive(Component)]
pub(super) struct CatalogOutput {
    pub(super) catalog: GitCatalog,
    pub(super) repo_root: String,
    pub(super) offset: usize,
    pub(super) revision: u32,
    pub(super) generation: u64,
    pub(super) result: Result<GitCatalogPage, GitOperationError>,
}

impl CatalogOutput {
    fn take_patch(&mut self, current: GitCatalogProgress) -> GitCatalogPatch {
        let catalog = self.catalog;
        let offset = u32::try_from(self.offset).unwrap_or(u32::MAX);
        match &mut self.result {
            Ok(page) => {
                let (entries, has_more) = match page {
                    GitCatalogPage::LocalBranches(entries, has_more) => (
                        GitCatalogEntries::LocalBranches(std::mem::take(entries)),
                        *has_more,
                    ),
                    GitCatalogPage::RemoteBranches(entries, has_more) => (
                        GitCatalogEntries::RemoteBranches(std::mem::take(entries)),
                        *has_more,
                    ),
                    GitCatalogPage::Tags(entries, has_more) => {
                        (GitCatalogEntries::Tags(std::mem::take(entries)), *has_more)
                    }
                    GitCatalogPage::Commits(entries, has_more) => (
                        GitCatalogEntries::Commits(std::mem::take(entries)),
                        *has_more,
                    ),
                    GitCatalogPage::Stashes(entries, has_more) => (
                        GitCatalogEntries::Stashes(std::mem::take(entries)),
                        *has_more,
                    ),
                };
                GitCatalogPatch {
                    catalog,
                    offset,
                    entries: Some(entries),
                    progress: GitCatalogProgress {
                        initialized: true,
                        loaded: true,
                        loading: false,
                        has_more,
                        failed: false,
                    },
                    message: None,
                }
            }
            Err(error) => GitCatalogPatch {
                catalog,
                offset,
                entries: None,
                progress: GitCatalogProgress {
                    initialized: current.initialized,
                    loaded: false,
                    loading: false,
                    has_more: false,
                    failed: true,
                },
                message: Some(error.message.clone()),
            },
        }
    }
}

fn deliver_outputs(
    mut outputs: Query<(Entity, &GitJob, &mut CatalogOutput)>,
    mut states: Query<(&mut GitState, &mut GitCatalogRevision)>,
    mut commands: Commands,
) {
    for (entity, job, mut output) in &mut outputs {
        commands.entity(entity).despawn();
        let Ok((mut state, mut revision)) = states.get_mut(job.webview) else {
            continue;
        };
        if state.snapshot.workspace != output.repo_root {
            continue;
        }
        let catalog = output.catalog;
        let offset = u32::try_from(output.offset).unwrap_or(u32::MAX);
        if state.snapshot.nonce != output.revision {
            if revision.finish(catalog, output.generation) {
                let mut progress = state.snapshot.catalog(catalog);
                progress.loading = false;
                state
                    .bypass_change_detection()
                    .snapshot
                    .catalog_mut(catalog)
                    .clone_from(&progress);
                let patch = GitCatalogPatch {
                    catalog,
                    offset,
                    entries: None,
                    progress,
                    message: None,
                };
                commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                    job.webview,
                    &patch,
                ));
            }
            continue;
        }
        if !revision.finish(catalog, output.generation) {
            continue;
        }
        if output.result.is_ok() && state.snapshot.repository.is_none() {
            continue;
        }
        let patch = output.take_patch(state.snapshot.catalog(catalog));
        state
            .bypass_change_detection()
            .snapshot
            .apply_catalog_patch(&patch);
        commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
            job.webview,
            &patch,
        ));
    }
}

fn start_jobs(
    jobs: PendingGitJobs<CatalogJob>,
    snapshots: Query<&CatalogSnapshot>,
    mut commands: Commands,
) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        let Some(owner) = jobs.owner(entity) else {
            continue;
        };
        let repo_root = repository.path().to_string_lossy().into_owned();
        let mut cached = None;
        for snapshot in &snapshots {
            if snapshot.matches(owner, &repository, &job) {
                cached = Some(Arc::clone(&snapshot.snapshot));
                break;
            }
        }
        if let Some(snapshot) = cached {
            commands.entity(entity).insert((
                GitJobRunning,
                CatalogOutput {
                    catalog: job.catalog,
                    repo_root,
                    offset: job.offset,
                    revision: job.revision,
                    generation: job.generation,
                    result: Ok(snapshot.page(job.offset, job.limit)),
                },
            ));
            continue;
        }
        let mut entity_commands = commands.entity(entity);
        if !jobs.has_operation(entity) {
            entity_commands.insert(Operation::bundle("git.read").expect("valid git read kind"));
        }
        if job.catalog == GitCatalog::Commits {
            entity_commands.insert((
                GitJobRunning,
                JobRequest(CatalogPageExec {
                    job,
                    repository,
                    repo_root,
                }),
            ));
            continue;
        }
        let source = SourceIdentity::capture(repository.path());
        entity_commands.insert((
            GitJobRunning,
            CatalogReadSource(source),
            JobRequest(CatalogSnapshotExec {
                catalog: job.catalog,
                current_branch: job.current_branch,
                repository,
            }),
        ));
    }
}

fn apply_page_results(
    mut jobs: Query<(Entity, &mut JobResult<CatalogPageExec>, Has<GitJobRetired>)>,
    mut commands: Commands,
) {
    for (entity, result, retired) in &mut jobs {
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, JobResult<CatalogPageExec>)>();
        if retired {
            entity_commands.remove::<GitJobRetired>();
            continue;
        }
        match std::mem::replace(&mut result.into_inner().0, Err(String::new())) {
            Ok(output) => {
                entity_commands.insert(output);
            }
            Err(message) => {
                entity_commands.insert(FailureOutput(GitOperationError { message }));
            }
        }
    }
}

fn apply_snapshot_results(
    mut jobs: Query<(
        Entity,
        &mut JobResult<CatalogSnapshotExec>,
        Has<GitJobRetired>,
    )>,
    mut commands: Commands,
) {
    for (entity, result, retired) in &mut jobs {
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(GitJobRunning, JobResult<CatalogSnapshotExec>)>();
        if retired {
            entity_commands.remove::<GitJobRetired>();
            continue;
        }
        match std::mem::replace(&mut result.into_inner().0, Err(String::new())) {
            Ok(output) => {
                entity_commands.insert(output);
            }
            Err(message) => {
                entity_commands.insert(FailureOutput(GitOperationError { message }));
            }
        }
    }
}

fn materialize_snapshots(
    outputs: Query<(
        Entity,
        &GitJob,
        &CatalogJob,
        &GitRepository,
        &CatalogReadSource,
        &CatalogSnapshotOutput,
    )>,
    states: Query<(&GitState, &GitCatalogRevision)>,
    snapshots: Query<(Entity, &CatalogSnapshot)>,
    mut commands: Commands,
) {
    for (entity, owner, job, repository, source, output) in &outputs {
        let valid = source.0.matches(repository.path());
        let result = match &output.0 {
            Ok(snapshot) if valid => {
                if states.get(owner.webview).is_ok_and(|(state, revision)| {
                    state.snapshot.nonce == job.revision
                        && PathIdentity::resolve(&state.snapshot.workspace)
                            == PathIdentity::resolve(repository.path())
                        && revision.accepts(job.catalog, job.generation)
                }) {
                    for (previous, snapshot) in &snapshots {
                        if snapshot.owner == owner.webview && snapshot.catalog == job.catalog {
                            commands.entity(previous).despawn();
                        }
                    }
                    commands.spawn((
                        Name::new("git.catalog.snapshot"),
                        CatalogSnapshot {
                            owner: owner.webview,
                            source: source.0.clone(),
                            catalog: job.catalog,
                            branch: job.current_branch.clone(),
                            revision: job.revision,
                            snapshot: Arc::clone(snapshot),
                            touched: Instant::now(),
                        },
                    ));
                }
                Ok(snapshot.page(job.offset, job.limit))
            }
            Ok(_) => Err(GitOperationError {
                message: "Git repository source changed".into(),
            }),
            Err(error) => Err(error.clone()),
        };
        commands
            .entity(entity)
            .remove::<CatalogSnapshotOutput>()
            .insert(CatalogOutput {
                catalog: job.catalog,
                repo_root: repository.path().to_string_lossy().into_owned(),
                offset: job.offset,
                revision: job.revision,
                generation: job.generation,
                result,
            });
    }
}

fn evict_snapshots(
    snapshots: Query<(Entity, &CatalogSnapshot)>,
    pages: Query<&GitState>,
    mut commands: Commands,
) {
    let mut retained = Vec::new();
    for (entity, snapshot) in &snapshots {
        if !pages
            .get(snapshot.owner)
            .is_ok_and(|page| page.snapshot.nonce == snapshot.revision)
        {
            commands.entity(entity).despawn();
            continue;
        }
        retained.push((snapshot.touched, entity));
    }
    retained.sort_by_key(|(touched, _)| *touched);
    let excess = retained.len().saturating_sub(CatalogSnapshot::CAPACITY);
    for (_, entity) in retained.into_iter().take(excess) {
        commands.entity(entity).despawn();
    }
}
