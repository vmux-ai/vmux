use std::sync::Arc;
use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, Lane};
use vmux_path::PathIdentity;

use crate::event::{GitCatalog, GitOperationError};
use crate::state::{GitCatalogEntries, GitCatalogPatch, GitCatalogProgress, GitUiState};

use super::super::job::CatalogJob;
use super::super::read::SourceIdentity;
use super::super::repository::{GitCatalogPage, GitCatalogSnapshot, GitRepository};
use super::super::state::{
    CatalogRevisionAccepts, CatalogRevisionFinished, GitCatalogRevision, GitState,
};
use super::start::PendingGitJobs;
use super::{FailureOutput, GitJob, GitJobRetired, GitJobRunning, JobPhaseSet};

pub(super) struct CatalogRunnerPlugin;

impl Plugin for CatalogRunnerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<CatalogPageOutcome>::default(),
            BlockingTaskPlugin::<CatalogSnapshotOutcome>::default(),
        ))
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

const CATALOG_SNAPSHOT_CAPACITY: usize = 128;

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

#[derive(Component)]
struct CatalogReadSource(SourceIdentity);

#[derive(Component)]
struct CatalogPageOutcome {
    catalog: GitCatalog,
    repo_root: String,
    offset: usize,
    revision: u32,
    generation: u64,
    result: Option<Result<GitCatalogPage, GitOperationError>>,
}

#[derive(Component)]
struct CatalogSnapshotOutcome(Option<Result<Arc<GitCatalogSnapshot>, GitOperationError>>);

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

impl From<(&mut CatalogOutput, GitCatalogProgress)> for GitCatalogPatch {
    fn from((output, current): (&mut CatalogOutput, GitCatalogProgress)) -> Self {
        let catalog = output.catalog;
        let offset = u32::try_from(output.offset).unwrap_or(u32::MAX);
        match &mut output.result {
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
                Self {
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
            Err(error) => Self {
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
            if CatalogRevisionFinished::from((&mut *revision, catalog, output.generation)).0 {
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
        if !CatalogRevisionFinished::from((&mut *revision, catalog, output.generation)).0 {
            continue;
        }
        if output.result.is_ok() && state.snapshot.repository.is_none() {
            continue;
        }
        let patch = GitCatalogPatch::from((&mut *output, state.snapshot.catalog(catalog)));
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, repository) in jobs.ready_with_repository() {
        let Some(owner) = jobs.owner(entity) else {
            continue;
        };
        let repo_root = repository.0.to_string_lossy().into_owned();
        let mut cached = None;
        for snapshot in &snapshots {
            if snapshot.owner == owner
                && snapshot.source.matches(&repository.0)
                && snapshot.catalog == job.catalog
                && snapshot.branch == job.current_branch
                && snapshot.revision == job.revision
            {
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
        if job.catalog == GitCatalog::Commits {
            if submit.spawn(entity, Lane::Short, move || CatalogPageOutcome {
                catalog: job.catalog,
                repo_root,
                offset: job.offset,
                revision: job.revision,
                generation: job.generation,
                result: Some(
                    GitCatalogPage::load(
                        &repository.0,
                        job.catalog,
                        &job.current_branch,
                        job.offset,
                        job.limit,
                    )
                    .map_err(|error| GitOperationError { message: error.0 }),
                ),
            }) {
                let mut entity_commands = commands.entity(entity);
                if !jobs.has_operation(entity) {
                    entity_commands.insert(OperationBundle::named("git.read"));
                }
                entity_commands.try_insert((GitJobRunning, OperationState::Running));
            }
            continue;
        }
        let source = SourceIdentity::capture(&repository.0);
        if submit.spawn(entity, Lane::Short, move || {
            let result = GitCatalogSnapshot::load(&repository.0, job.catalog, &job.current_branch)
                .map_err(|error| GitOperationError { message: error.0 })
                .and_then(|snapshot| {
                    snapshot.ok_or_else(|| GitOperationError {
                        message: "catalog does not support snapshots".into(),
                    })
                });
            CatalogSnapshotOutcome(Some(result.map(Arc::new)))
        }) {
            let mut entity_commands = commands.entity(entity);
            if !jobs.has_operation(entity) {
                entity_commands.insert(OperationBundle::named("git.read"));
            }
            entity_commands.try_insert((
                GitJobRunning,
                OperationState::Running,
                CatalogReadSource(source),
            ));
        }
    }
}

type CompletedCatalogPages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut CatalogPageOutcome>,
        Option<&'static BlockingTaskFailed<CatalogPageOutcome>>,
        Has<GitJobRetired>,
    ),
    Or<(
        With<CatalogPageOutcome>,
        With<BlockingTaskFailed<CatalogPageOutcome>>,
    )>,
>;

type CompletedCatalogSnapshots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut CatalogSnapshotOutcome>,
        Option<&'static BlockingTaskFailed<CatalogSnapshotOutcome>>,
        Has<GitJobRetired>,
    ),
    Or<(
        With<CatalogSnapshotOutcome>,
        With<BlockingTaskFailed<CatalogSnapshotOutcome>>,
    )>,
>;

fn apply_page_results(mut jobs: CompletedCatalogPages, mut commands: Commands) {
    for (entity, outcome, failed, retired) in &mut jobs {
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(
            GitJobRunning,
            CatalogPageOutcome,
            BlockingTaskFailed<CatalogPageOutcome>,
        )>();
        if retired {
            entity_commands.remove::<GitJobRetired>();
            continue;
        }
        match (outcome, failed) {
            (Some(mut outcome), _) => {
                let result = outcome.result.take().unwrap_or_else(|| {
                    Err(GitOperationError {
                        message: "catalog page result consumed".into(),
                    })
                });
                entity_commands.insert(CatalogOutput {
                    catalog: outcome.catalog,
                    repo_root: std::mem::take(&mut outcome.repo_root),
                    offset: outcome.offset,
                    revision: outcome.revision,
                    generation: outcome.generation,
                    result,
                });
            }
            (None, Some(failed)) => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: failed.error.to_string(),
                }));
            }
            (None, None) => {}
        }
    }
}

fn apply_snapshot_results(mut jobs: CompletedCatalogSnapshots, mut commands: Commands) {
    for (entity, outcome, failed, retired) in &mut jobs {
        let mut entity_commands = commands.entity(entity);
        entity_commands.remove::<(
            GitJobRunning,
            CatalogSnapshotOutcome,
            BlockingTaskFailed<CatalogSnapshotOutcome>,
        )>();
        if retired {
            entity_commands.remove::<GitJobRetired>();
            continue;
        }
        match (outcome, failed) {
            (Some(mut outcome), _) => {
                let result = outcome.0.take().unwrap_or_else(|| {
                    Err(GitOperationError {
                        message: "catalog snapshot result consumed".into(),
                    })
                });
                entity_commands.insert(CatalogSnapshotOutput(result));
            }
            (None, Some(failed)) => {
                entity_commands.insert(FailureOutput(GitOperationError {
                    message: failed.error.to_string(),
                }));
            }
            (None, None) => {}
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
        let valid = source.0.matches(&repository.0);
        let result = match &output.0 {
            Ok(snapshot) if valid => {
                if states.get(owner.webview).is_ok_and(|(state, revision)| {
                    state.snapshot.nonce == job.revision
                        && PathIdentity::resolve(&state.snapshot.workspace)
                            == PathIdentity::resolve(&repository.0)
                        && CatalogRevisionAccepts::from((revision, job.catalog, job.generation)).0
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
                repo_root: repository.0.to_string_lossy().into_owned(),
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
    let excess = retained.len().saturating_sub(CATALOG_SNAPSHOT_CAPACITY);
    for (_, entity) in retained.into_iter().take(excess) {
        commands.entity(entity).despawn();
    }
}
